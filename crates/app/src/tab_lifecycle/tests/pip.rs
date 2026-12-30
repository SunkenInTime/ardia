use super::*;
use engine::{EngineEvent, PipKind, PipState};
use state::tab_use::TabUse;

fn report(world: &World, page: EngineTabId, kind: PipKind, active: bool) {
    world.app.note_media_event(&EngineEvent::PipChanged {
        tab: page,
        state: PipState {
            kind,
            active,
            ..PipState::default()
        },
    });
}

#[test]
fn pip_exit_keeps_the_page_awake_until_the_engine_confirms() {
    for kind in [PipKind::Document, PipKind::Video] {
        let world = World::without_worker(1);
        let tab = &world.hidden[0];
        let page = world.engine_tab(tab);
        let now = lifecycle_now() + 4 * 60 * MINUTE_MS;
        world.unused_after("1h");
        world.seen(tab, now - 3 * 60 * MINUTE_MS);
        report(&world, page, kind, true);
        world.app.toggle_pip_for(tab.clone());
        assert!(!world.app.media_pip_open_for(tab));
        assert_eq!(
            world.app.store().snapshot().tabs[tab].live.in_use,
            TabUse::PICTURE_IN_PICTURE
        );
        assert!(
            world.app.sleep_unused_tabs(now).is_empty(),
            "{kind:?} still owns the page"
        );
        assert!(world.unused_asks().is_empty());
        report(&world, page, kind, false);
        assert_eq!(world.app.sleep_unused_tabs(now), std::slice::from_ref(tab));
        assert!(world.asleep(tab));
        report(&world, page, kind, true);
        assert!(!world.app.media_pip_open_for(tab));
    }
}

#[derive(Clone, Copy, Debug)]
enum End {
    CloseTab,
    CloseWindow,
    Sleep,
}

#[test]
fn pip_ownership_across_little_ardia_handoffs() {
    for steps in 0..=3 {
        for promote in (0..=steps).map(Some).chain([None]) {
            handoff(steps, promote, End::CloseTab);
            handoff(steps, promote, End::CloseWindow);
            if promote.is_some() {
                handoff(steps, promote, End::Sleep);
            }
        }
    }
}

fn handoff(steps: usize, promote: Option<usize>, end: End) {
    let world = World::without_worker(0);
    let app = &world.app;
    let little = app
        .dispatch_action(Action::OpenWindow {
            kind: WindowKind::LittleArdia,
            profile: None,
            url: Some("https://video.example/".into()),
            frame: None,
        })
        .unwrap()
        .window
        .unwrap();
    world.pump();
    let tab = app
        .store()
        .snapshot()
        .active_tab(little.as_str())
        .unwrap()
        .id
        .clone();
    let page = world.engine_tab(&tab);
    let kind = PipKind::Document;
    app.note_media_event(&resumed_frame_media(page));
    for step in 0..=steps {
        match step {
            0 => {}
            1 => report(&world, page, kind, true),
            2 => app.toggle_pip_for(tab.clone()),
            _ => report(&world, page, kind, false),
        }
        if promote == Some(step) {
            app.dispatch_action(Action::PromoteLittleArdia {
                window: little.clone(),
            })
            .unwrap();
            world.pump();
            assert_eq!(app.window_of(&tab), app.window_of(&world.front));
        }
        let window = app.window_of(&tab).unwrap();
        for fullscreen in [true, false] {
            world.engine.emit(EngineEvent::FullscreenChanged {
                window: app.engine_window(&window).unwrap(),
                tab: page,
                fullscreen,
            });
            world.pump();
            let state = app.store().snapshot();
            let listed = &state.tabs[&tab];
            assert_eq!(listed.live.fullscreen, fullscreen);
            assert_eq!(world.engine_tab(&tab), page);
            assert!(listed.live.in_use.contains(TabUse::PLAYING));
            assert_eq!(app.media_pip_open_for(&tab), step == 1);
            let owns = matches!(step, 1 | 2);
            assert_eq!(
                listed.live.in_use.contains(TabUse::PICTURE_IN_PICTURE),
                owns
            );
            let facts = app.sleep_facts(&state, listed, &app.shown_family(&state), lifecycle_now());
            assert_eq!(facts.picture_in_picture, owns, "{step} {promote:?} {end:?}");
        }
    }
    match end {
        End::CloseTab => {
            app.dispatch_action(Action::CloseTabs {
                tabs: vec![tab.clone()],
                last_closes_window: false,
            })
            .unwrap();
        }
        End::CloseWindow => {
            app.dispatch_action(Action::CloseWindow {
                window: app.window_of(&tab).unwrap(),
            })
            .unwrap();
        }
        End::Sleep => {
            world.activate(&world.front);
            assert!(world.engine.discard(page).unwrap());
        }
    }
    world.pump();
    match end {
        End::Sleep => assert!(world.asleep(&tab)),
        _ => assert!(app.window_of(&tab).is_none()),
    }
    for active in [false, true] {
        report(&world, page, kind, active);
        app.note_media_event(&resumed_frame_media(page));
        assert_media_ended(&world, &tab);
        assert!(app.bridge.lock().media.tabs_with_pip().all(|id| id != &tab));
    }
}
