use super::*;
use engine::{EngineEvent, MediaAccess, PipState};
use state::actions::NewTab;
use state::model::{Orientation, TabPin};

fn page_kind(world: &World, tab: &TabId) -> PageKind {
    world.app.store().snapshot().tabs[tab].page.kind.clone()
}

fn put_to_sleep(world: &World, tab: &TabId) -> EngineTabId {
    let page = world.engine_tab(tab);
    assert!(world.engine.discard(page).unwrap());
    world.pump();
    assert!(world.asleep(tab));
    page
}

fn woke(tab: EngineTabId) -> EngineEvent {
    EngineEvent::DiscardedChanged {
        tab,
        discarded: false,
        reason: None,
    }
}

struct Pair {
    world: World,
    woken: TabId,
    never_slept: TabId,
}

impl Pair {
    fn new() -> Pair {
        let world = World::new(2);
        let [woken, never_slept] = [world.hidden[0].clone(), world.hidden[1].clone()];
        world.unused_after("1h");
        put_to_sleep(&world, &woken);
        world.activate(&woken);
        world.activate(&never_slept);
        world.activate(&world.front);
        assert_eq!(page_kind(&world, &woken), page_kind(&world, &never_slept));
        Pair {
            world,
            woken,
            never_slept,
        }
    }

    fn both(&self, act: impl Fn(&World, &TabId, EngineTabId)) {
        for tab in [&self.woken, &self.never_slept] {
            act(&self.world, tab, self.world.engine_tab(tab));
        }
        self.world.pump();
    }

    fn slept_after_three_hours(&self) -> [bool; 2] {
        let now = lifecycle_now() + 3 * 60 * MINUTE_MS;
        self.world
            .app
            .sleep_unused_tabs_with_slice(now, SLEEPS_PER_TICK, u64::MAX);
        self.world.pump();
        [&self.woken, &self.never_slept].map(|tab| self.world.asleep(tab))
    }

    fn vetoes(&self) -> [Option<SleepVeto>; 2] {
        let state = self.world.app.store().snapshot();
        let shown = self.world.app.shown_family(&state);
        let now = lifecycle_now() + 3 * 60 * MINUTE_MS;
        [&self.woken, &self.never_slept].map(|tab| {
            let facts = self
                .world
                .app
                .unused_facts(&state, &state.tabs[tab], &shown, now);
            let plan = unused_tabs_to_sleep(&[facts], now, 60 * MINUTE_MS);
            plan.vetoed.first().map(|(_, veto)| *veto)
        })
    }
}

#[test]
fn a_sleeping_tab_counts_as_loaded_once_a_click_woke_it() {
    let world = World::new(1);
    let tab = world.hidden[0].clone();
    let page = put_to_sleep(&world, &tab);
    world.activate(&tab);
    assert!(!world.engine.tab_info(page).unwrap().discarded);
    assert_eq!(page_kind(&world, &tab), PageKind::Loaded);
    world.activate(&world.front);
    let state = world.app.store().snapshot();
    assert!(!state::pin_share::is_page_unloaded(&state, &tab));
    let row = crate::control_tabs::tab_row(&state, tab.as_str());
    assert_eq!(row["page"], json!("loaded"));
    let info = crate::plugins::v3::host::browser::tab_info(&state, &tab).unwrap();
    assert!(!info.unloaded);
}

#[test]
fn a_tab_the_engine_woke_before_the_click_counts_as_loaded() {
    for clicked in [false, true] {
        let world = World::new(1);
        let tab = world.hidden[0].clone();
        let page = put_to_sleep(&world, &tab);
        assert!(world.engine.wake_if_sleeping(page).unwrap());
        if clicked {
            world
                .app
                .dispatch_quietly(Action::ActivateTab { tab: tab.clone() });
        }
        world.pump();
        assert_eq!(page_kind(&world, &tab), PageKind::Loaded, "{clicked}");
    }
}

#[test]
fn a_page_woken_in_one_window_moves_to_the_other_instead_of_opening_twice() {
    let world = World::new(1);
    let first = world.hidden[0].clone();
    let state = || world.app.store().snapshot();
    let a = state().tabs[&first].window_id.clone();
    world.app.dispatch_quietly(Action::SetPin {
        tab: first.clone(),
        pin: Some(TabPin::Row),
    });
    let opened = world.app.dispatch_action(Action::OpenWindow {
        kind: state::windows::WindowKind::Main,
        profile: None,
        url: None,
        frame: None,
    });
    let b = opened.unwrap().window.unwrap();
    world.pump();
    let copy = |window: &WindowId| {
        let state = state();
        let mut tabs = state.windows[window].tab_ids.iter();
        let copy = tabs.find(|t| state.tabs[*t].pin_key() == first.as_str());
        copy.unwrap().clone()
    };
    let page = put_to_sleep(&world, &copy(&a));
    world.activate(&copy(&a));
    world.activate(&copy(&b));
    world.engine.emit(woke(page));
    world.pump();
    let tabs = [copy(&a), copy(&b)];
    let loaded = tabs.each_ref().map(|t| state().tabs[t].page.has_page());
    assert_eq!(loaded, [false, true], "the page moved to the second window");
    assert_eq!(world.app.engine_tab(&tabs[1]), Some(page));
    let open = tabs.iter().filter_map(|t| world.app.engine_tab(t));
    let awake = open.filter(|page| !world.engine.tab_info(*page).unwrap().discarded);
    assert_eq!(awake.count(), 1);

    let shows_the_page = |tab: &TabId| {
        let holder = PageKind::Frozen {
            holder: tabs[1].clone(),
        };
        assert_eq!(page_kind(&world, tab), holder);
        assert!(state().tabs[&tabs[1]].page.has_page());
    };
    shows_the_page(&tabs[0]);
    let before = state();
    world.app.mark_woken_page(&tabs[0]);
    assert!(std::sync::Arc::ptr_eq(&before.tabs, &state().tabs));
    shows_the_page(&tabs[0]);
    world.pump();
    shows_the_page(&tabs[0]);
}

#[test]
fn a_new_tab_without_an_address_stays_an_untouched_one_after_it_woke() {
    let world = World::new(1);
    let window = world.app.store().snapshot().window_order[0].clone();
    let opened = world.app.dispatch_action(Action::NewTab {
        window,
        tab: NewTab::default(),
    });
    let blank = opened.unwrap().tab.unwrap();
    let untouched = || {
        let state = world.app.store().snapshot();
        state.is_empty_card_tab(&state.tabs[&blank])
    };
    assert!(untouched());
    world.activate(&world.front);
    world.app.dispatch_quietly(Action::SleepTabs {
        tabs: vec![blank.clone()],
    });
    assert!(world.asleep(&blank));
    world
        .app
        .dispatch_quietly(Action::ActivateTab { tab: blank.clone() });
    world.app.mark_woken_page(&blank);
    assert!(untouched());
    assert_eq!(page_kind(&world, &blank), PageKind::Idle);
}

#[test]
fn a_late_report_marks_no_tab_that_sleeps_again_or_closed() {
    let world = World::new(2);
    let [again, closed] = [world.hidden[0].clone(), world.hidden[1].clone()];
    put_to_sleep(&world, &again);
    world.activate(&again);
    world.activate(&world.front);
    let page = put_to_sleep(&world, &again);
    world.engine.emit(woke(page));
    world.pump();
    assert!(world.asleep(&again));

    let page = put_to_sleep(&world, &closed);
    world.app.dispatch_quietly(Action::CloseTabs {
        tabs: vec![closed.clone()],
        last_closes_window: false,
    });
    world.engine.emit(woke(page));
    world.pump();
    assert!(!world.app.store().snapshot().tabs.contains_key(&closed));
}

#[test]
fn a_late_report_never_brings_back_an_older_address() {
    let typed = "https://typed.example/";
    for clicked in [false, true] {
        let world = World::new(1);
        let tab = world.hidden[0].clone();
        let page = put_to_sleep(&world, &tab);
        if clicked {
            world
                .app
                .dispatch_quietly(Action::ActivateTab { tab: tab.clone() });
        }
        world
            .app
            .dispatch_action(Action::Navigate {
                tab: tab.clone(),
                input: typed.into(),
            })
            .unwrap();
        assert!(!world.engine.tab_info(page).unwrap().discarded);
        world.app.mark_woken_page(&tab);
        let state = world.app.store().snapshot();
        let going = state.tabs[&tab].live.navigation.as_deref();
        assert_eq!(going, Some(typed), "clicked {clicked}");
        assert!(!state.tabs[&tab].live.discarded, "clicked {clicked}");
        world.engine.emit(woke(page));
        world.pump();
        let state = world.app.store().snapshot();
        assert_eq!(state.tabs[&tab].url, typed, "clicked {clicked}");
        assert_eq!(world.engine.tab_info(page).unwrap().url, typed);
    }
}

#[test]
fn a_page_that_moved_on_while_waking_keeps_its_new_address() {
    let moved = "https://moved.example/";
    let world = World::new(1);
    let tab = world.hidden[0].clone();
    let page = put_to_sleep(&world, &tab);
    world
        .app
        .dispatch_quietly(Action::ActivateTab { tab: tab.clone() });
    world.engine.emit(EngineEvent::UrlChanged {
        tab: page,
        url: moved.into(),
    });
    world.engine.emit(woke(page));
    world.pump();
    assert_eq!(world.app.store().snapshot().tabs[&tab].url, moved);
    assert_eq!(page_kind(&world, &tab), PageKind::Loaded);
}

#[test]
fn an_unused_woken_tab_sleeps_again_like_one_that_never_slept() {
    let pair = Pair::new();
    assert_eq!(pair.vetoes(), [None, None]);
    assert_eq!(pair.slept_after_three_hours(), [true, true]);
}

#[test]
fn what_the_app_notes_about_a_page_keeps_a_woken_tab_awake_too() {
    type Start = fn(&World, &TabId, EngineTabId);
    let sound: Start = |world, _, page| world.engine.simulate_audio(page, true).unwrap();
    let sound_ended: Start = |world, tab, _| {
        let later = lifecycle_now() + 3 * 60 * MINUTE_MS;
        let mut bridge = world.app.bridge.lock();
        bridge.lifecycle.last_audible_at.insert(tab.clone(), later);
    };
    let call: Start = |world, _, page| {
        world.engine.emit(EngineEvent::MediaAccessChanged {
            tab: page,
            access: MediaAccess {
                camera: true,
                microphone: true,
                ..MediaAccess::default()
            },
        });
    };
    let screen: Start = |world, _, page| world.engine.simulate_capture(page, true).unwrap();
    let pip: Start = |world, _, page| {
        world.engine.emit(EngineEvent::PipChanged {
            tab: page,
            state: PipState {
                active: true,
                ..PipState::default()
            },
        });
    };
    let loading: Start = |world, _, page| {
        world.engine.emit(EngineEvent::LoadingChanged {
            tab: page,
            loading: true,
        });
    };
    for (start, veto) in [
        (sound, SleepVeto::Audible),
        (sound_ended, SleepVeto::RecentlyAudible),
        (call, SleepVeto::Call),
        (screen, SleepVeto::Call),
        (pip, SleepVeto::PictureInPicture),
        (loading, SleepVeto::Loading),
    ] {
        let pair = Pair::new();
        pair.both(start);
        assert_eq!(pair.vetoes(), [Some(veto); 2]);
        assert_eq!(pair.slept_after_three_hours(), [false; 2], "{veto:?}");
    }
}

#[test]
fn a_report_right_after_the_wake_up_is_not_lost() {
    for sleeps in [false, true] {
        let world = World::new(1);
        let tab = world.hidden[0].clone();
        let page = world.engine_tab(&tab);
        if sleeps {
            put_to_sleep(&world, &tab);
        }
        world
            .app
            .dispatch_quietly(Action::ActivateTab { tab: tab.clone() });
        world.app.reconcile();
        world.engine.simulate_audio(page, true).unwrap();
        world.engine.simulate_capture(page, true).unwrap();
        world.pump();
        let state = world.app.store().snapshot();
        assert!(state.tabs[&tab].live.audible, "{sleeps}");
        assert!(world.app.bridge.lock().runtime(&tab).capturing());
    }
}

#[test]
fn what_the_engine_answers_keeps_a_woken_tab_awake_too() {
    for code in [
        4, 5, 6, 8, 15, 16, 17, 20, 24, 26, 27, 100, 101, 102, 103, 104, 106, 107, 108, 109,
    ] {
        let pair = Pair::new();
        pair.world.engine.set_sleeps_unused_natively(false);
        pair.both(|world, _, page| world.engine.set_soft_keeps(page, vec![code]));
        assert_eq!(pair.slept_after_three_hours(), [false; 2], "code {code}");
        pair.both(|world, _, page| world.engine.set_soft_keeps(page, Vec::new()));
        pair.world
            .app
            .bridge
            .lock()
            .lifecycle
            .unused_refused
            .clear();
        assert_eq!(pair.slept_after_three_hours(), [true; 2], "code {code}");
    }
}

#[test]
fn a_woken_tab_on_screen_in_a_split_or_held_by_a_script_stays_awake_too() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let pair = Pair::new();
    let held = vec![pair.woken.clone(), pair.never_slept.clone()];
    crate::control_tabs::hold_tabs_for_tests("agent", held);
    assert_eq!(pair.vetoes(), [Some(SleepVeto::CliSession); 2]);
    assert_eq!(pair.slept_after_three_hours(), [false; 2]);
    crate::control_tabs::release_all_holds();

    pair.world
        .app
        .dispatch_action(Action::SplitTabs {
            tabs: vec![pair.woken.clone(), pair.never_slept.clone()],
            orientation: Orientation::Horizontal,
        })
        .unwrap();
    pair.world.activate(&pair.woken);
    assert_eq!(pair.vetoes(), [Some(SleepVeto::Shown); 2]);
    assert_eq!(pair.slept_after_three_hours(), [false; 2]);

    let window = pair.world.app.store().snapshot().window_order[0].clone();
    pair.world.app.dispatch_quietly(Action::NewTab {
        window,
        tab: NewTab {
            url: Some("https://elsewhere.example/".into()),
            ..NewTab::default()
        },
    });
    pair.world.pump();
    assert_eq!(pair.slept_after_three_hours(), [true; 2]);
}

#[test]
fn a_delayed_wake_cannot_hide_unsaved_work_after_the_next_wake() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::without_worker(1);
    let tab = &world.hidden[0];
    let page = put_to_sleep(&world, tab);
    world.activate(tab);
    world.activate(&world.front);
    assert_eq!(put_to_sleep(&world, tab), page);
    world.engine.emit(woke(page));
    world
        .app
        .apply_counted_events(world.app.feed.take_counted());
    assert!(world.asleep(tab));
    assert!(world.app.bridge.lock().runtime(tab).asleep());
    assert!(world.app.bridge.lock().media.waiting_for_wake.contains(tab));

    assert!(world.engine.wake_if_sleeping(page).unwrap());
    world.pump();
    world.engine.set_soft_keeps(page, vec![26]);
    assert!(world.app.without_unsaved_work(vec![tab.clone()]).is_empty());
    assert_eq!(page_kind(&world, tab), PageKind::Loaded);
}

#[test]
fn a_delayed_discard_cannot_hide_unsaved_work_after_a_wake() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::without_worker(1);
    let tab = &world.hidden[0];
    let page = put_to_sleep(&world, tab);
    assert!(world.engine.wake_if_sleeping(page).unwrap());
    world.pump();
    world.engine.set_soft_keeps(page, vec![26]);
    world.engine.emit(EngineEvent::DiscardedChanged {
        tab: page,
        discarded: true,
        reason: Some("proactive".into()),
    });
    world.pump();
    assert!(world.app.without_unsaved_work(vec![tab.clone()]).is_empty());
    assert_eq!(page_kind(&world, tab), PageKind::Loaded);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Wake,
    Report(bool),
    Switch,
    Navigate,
    Reload,
    Close,
}

#[test]
fn every_order_of_a_wake_a_delayed_report_and_a_tab_action_keeps_the_live_page() {
    use Step::*;
    let _scope = crate::control_scope::ControlScope::isolated();
    for action in [Switch, Navigate, Reload, Close] {
        for report in [Report(true), Report(false)] {
            for order in [
                [Wake, report, action],
                [Wake, action, report],
                [report, Wake, action],
                [report, action, Wake],
                [action, Wake, report],
                [action, report, Wake],
            ] {
                for drains in 0..4 {
                    check_order(order, drains);
                }
            }
        }
    }
}

fn check_order(order: [Step; 3], drains: usize) {
    let world = World::without_worker(1);
    let tab = &world.hidden[0];
    let page = put_to_sleep(&world, tab);
    let typed = "https://typed.example/";
    let mut closed = false;
    for (i, step) in order.into_iter().enumerate() {
        match step {
            Step::Wake if closed => world.engine.emit(woke(page)),
            Step::Wake => {
                world.engine.wake_if_sleeping(page).unwrap();
            }
            Step::Report(discarded) => world.engine.emit(EngineEvent::DiscardedChanged {
                tab: page,
                discarded,
                reason: discarded.then(|| "proactive".into()),
            }),
            Step::Switch => {
                world
                    .app
                    .dispatch_quietly(Action::ActivateTab { tab: tab.clone() });
            }
            Step::Navigate => {
                world
                    .app
                    .dispatch_action(Action::Navigate {
                        tab: tab.clone(),
                        input: typed.into(),
                    })
                    .unwrap();
            }
            Step::Reload => world
                .engine
                .tab_command(page, engine::TabCommand::Reload)
                .unwrap(),
            Step::Close => {
                world.app.dispatch_quietly(Action::CloseTabs {
                    tabs: vec![tab.clone()],
                    last_closes_window: false,
                });
                closed = true;
            }
        }
        if drains & (1 << i) != 0 {
            world.pump();
        }
    }
    world.pump();
    let state = world.app.store().snapshot();
    if closed {
        assert!(!state.tabs.contains_key(tab), "{order:?} {drains}");
        assert_eq!(world.app.engine_tab(tab), None, "{order:?} {drains}");
        return;
    }
    let listed = &state.tabs[tab];
    assert_eq!(listed.page.kind, PageKind::Loaded, "{order:?} {drains}");
    assert!(!listed.live.discarded, "{order:?} {drains}");
    assert_eq!(
        world.app.engine_media_tab(page).as_ref(),
        Some(tab),
        "{order:?} {drains}"
    );
    assert!(
        !world.engine.tab_info(page).unwrap().discarded,
        "{order:?} {drains}"
    );
    if order.contains(&Step::Navigate) {
        assert_eq!(listed.url, typed, "{order:?} {drains}");
        assert_eq!(world.engine.tab_info(page).unwrap().url, typed);
    }
    if order.contains(&Step::Switch) {
        assert_eq!(state.windows[&listed.window_id].active_tab(), Some(tab));
    }
}

#[test]
fn cleanup_checks_for_edits_even_before_the_wake_report_arrives() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::without_worker(1);
    let tab = &world.hidden[0];
    let page = put_to_sleep(&world, tab);
    assert!(world.engine.wake_if_sleeping(page).unwrap());
    assert!(world.asleep(tab));
    for code in [26, 27, 100, 102] {
        world.engine.set_soft_keeps(page, vec![code]);
        assert!(
            world.app.without_unsaved_work(vec![tab.clone()]).is_empty(),
            "{code}"
        );
    }
    world.engine.set_soft_keeps(page, Vec::new());
    assert_eq!(
        world.app.without_unsaved_work(world.hidden.clone()),
        world.hidden
    );
}

#[test]
fn a_discard_and_wake_in_one_batch_retire_only_the_old_media() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::without_worker(1);
    let tab = &world.hidden[0];
    let page = world.engine_tab(tab);
    playing_events(&world, page);
    assert!(world.engine.discard(page).unwrap());
    playing_events(&world, page);
    assert!(world.engine.wake_if_sleeping(page).unwrap());
    world.pump();
    assert_media_ended(&world, tab);
    playing_events(&world, page);
    world.pump();
    assert!(world.app.media_session_of(tab).is_some());
    assert!(world.app.store().snapshot().tabs[tab].live.audible);
}

#[test]
fn a_woken_page_keeps_its_protections_even_under_critical_pressure() {
    let _scope = crate::control_scope::ControlScope::isolated();
    for code in [26, 27, 100, 101, 102, 104, 106] {
        let world = World::without_worker(3);
        let [protected, playing, ordinary] = [&world.hidden[0], &world.hidden[1], &world.hidden[2]];
        let page = put_to_sleep(&world, protected);
        world.engine.emit(woke(page));
        world.pump();
        assert!(world.engine.wake_if_sleeping(page).unwrap());
        world
            .engine
            .simulate_audio(world.engine_tab(playing), true)
            .unwrap();
        world.pump();
        let state = world.app.store().snapshot();
        let awake = world.app.awake_engine_tabs(&state);
        let mut rules = sleep_rules(
            &state.settings,
            Some(&SystemState {
                memory_pressure: MemoryPressure::Critical,
                ..system(8)
            }),
        )
        .unwrap();
        rules.tabs = 1;
        let now = lifecycle_now() + 3 * 60 * MINUTE_MS;
        world.engine.set_soft_keeps(page, vec![code]);
        world.app.sweep(&state, &awake, &rules, now, None);
        assert_eq!(
            world.app.bridge.lock().lifecycle.kept_at.get(protected),
            Some(&now),
            "{code}"
        );
        world.pump();
        assert!(!world.asleep(protected), "{code}");
        assert!(!world.asleep(playing));
        assert!(!world.asleep(&world.front));
        assert!(world.asleep(ordinary));
    }
}
