use super::*;
use ardia_engine::{EngineEvent, MediaAccess, PipState};
use ardia_state::actions::NewTab;
use ardia_state::model::{Orientation, TabPin};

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
        let now = ardia_state::store::now_ms() + 3 * 60 * MINUTE_MS;
        self.world
            .app
            .sleep_unused_tabs_with_slice(now, SLEEPS_PER_TICK, u64::MAX);
        self.world.pump();
        [&self.woken, &self.never_slept].map(|tab| self.world.asleep(tab))
    }

    fn vetoes(&self) -> [Option<SleepVeto>; 2] {
        let state = self.world.app.store().snapshot();
        let shown = self.world.app.shown_family(&state);
        let now = ardia_state::store::now_ms() + 3 * 60 * MINUTE_MS;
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
    assert!(!ardia_state::pin_share::is_page_unloaded(&state, &tab));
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
        kind: ardia_state::windows::WindowKind::Main,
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
        let later = ardia_state::store::now_ms() + 3 * 60 * MINUTE_MS;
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
            .unused_ask_again_at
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
