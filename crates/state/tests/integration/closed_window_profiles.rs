use crate::common::{World, check_invariants, data_dir_with};
use state::actions::{Action, PageUpdate};
use state::ids::{ProfileId, TabId, WindowId};
use state::model::TabPin;
use state::persistence::session::{LoadOptions, SESSION, SessionSource, load};
use state::windows::WindowKind;
use state::{BrowserState, IdGen};

fn open_in(w: &mut World, profile: &ProfileId, url: &str) -> WindowId {
    let opened = w.act(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(profile.clone()),
        url: None,
        frame: None,
    });
    let window = opened.window.expect("a window");
    w.open_tab(&window, url);
    window
}

fn switch(w: &mut World, window: &WindowId, to: &ProfileId) {
    w.act(Action::SwitchProfile {
        window: window.clone(),
        profile: to.clone(),
    });
}

fn show_only_a_pin(w: &mut World, window: &WindowId, profile: &ProfileId, url: &str) {
    switch(w, window, profile);
    let pin = w.open_tab(window, url);
    w.set_pin(&pin, Some(TabPin::Row));
    let regular: Vec<TabId> = w
        .state
        .tabs
        .values()
        .filter(|t| t.window_id == *window && t.profile_id == *profile && !t.is_pinned())
        .map(|t| t.id.clone())
        .collect();
    w.close(&regular.iter().collect::<Vec<_>>());
    assert_eq!(w.state.windows[window].profile_id, *profile);
}

fn close_window(w: &mut World, window: WindowId) {
    w.act(Action::CloseWindow { window });
}

fn delete(w: &mut World, profile: &ProfileId) {
    w.act(Action::DeleteProfile {
        profile: profile.clone(),
    });
}

#[test]
fn a_closed_window_with_only_pins_of_a_deleted_profile_shows_the_profile_of_its_tabs() {
    let mut w = World::new();
    let home = w.default_profile();
    open_in(&mut w, &home, "https://home.test/");
    let kept = w.create_profile("Kept");
    let gone = w.create_profile("Gone");
    let window = open_in(&mut w, &kept, "https://kept.test/");
    show_only_a_pin(&mut w, &window, &gone, "https://pin.test/");
    close_window(&mut w, window);
    let entry = w.state.closed.windows.last().expect("a closed window");
    assert_eq!(entry.window.profile_id.as_ref(), Some(&gone));
    assert!(entry.tabs.iter().all(|t| t.snapshot.profile_id == kept));

    delete(&mut w, &gone);

    let entry = w.state.closed.windows.last().expect("a closed window");
    assert_eq!(entry.window.profile_id.as_ref(), Some(&kept));
    let back = w.act(Action::ReopenClosed { window: None });
    let back = back.window.expect("the window is back");
    assert_eq!(w.state.windows[&back].profile_id, kept);
    assert_eq!(w.active_url(&back), "https://kept.test/");
    check_invariants(&w.state);
}

#[test]
fn a_closed_window_left_with_several_profiles_shows_the_one_shown_last() {
    for last_is_first in [false, true] {
        let mut w = World::new();
        let home = w.default_profile();
        open_in(&mut w, &home, "https://home.test/");
        let one = w.create_profile("One");
        let two = w.create_profile("Two");
        let gone = w.create_profile("Gone");
        let window = open_in(&mut w, &one, "https://one.test/");
        switch(&mut w, &window, &two);
        w.open_tab(&window, "https://two.test/");
        if last_is_first {
            switch(&mut w, &window, &one);
        }
        show_only_a_pin(&mut w, &window, &gone, "https://pin.test/");
        close_window(&mut w, window);

        delete(&mut w, &gone);

        let shown = if last_is_first { &one } else { &two };
        let entry = w.state.closed.windows.last().expect("a closed window");
        assert_eq!(entry.window.profile_id.as_ref(), Some(shown));
        check_invariants(&w.state);
    }
}

#[test]
fn deleting_a_profile_leaves_a_last_window_with_only_pins_of_another_one_alone() {
    let mut w = World::new();
    let home = w.default_profile();
    let gone = w.create_profile("Gone");
    let window = open_in(&mut w, &home, "https://closed.test/");
    show_only_a_pin(&mut w, &window, &home, "https://pin.test/");
    close_window(&mut w, window);
    let before = w.state.closed.windows.clone();
    let entry = before.last().expect("the last window");
    assert!(entry.last_window && entry.tabs.is_empty());

    delete(&mut w, &gone);

    assert_eq!(w.state.closed.windows, before);
    let back = w.act(Action::OpenLastWindowOrNew);
    let back = back.window.expect("the window is back");
    assert_eq!(w.active_url(&back), "https://pin.test/");
    check_invariants(&w.state);
}

#[test]
fn deleting_a_profile_takes_the_last_window_with_only_its_pins_along() {
    let mut w = World::new();
    let gone = w.create_profile("Gone");
    let window = open_in(&mut w, &gone, "https://closed.test/");
    show_only_a_pin(&mut w, &window, &gone, "https://pin.test/");
    close_window(&mut w, window);
    let entry = w.state.closed.windows.last().expect("the last window");
    assert!(entry.last_window && entry.tabs.is_empty());

    delete(&mut w, &gone);

    assert!(w.state.closed.windows.is_empty());
    w.act(Action::OpenLastWindowOrNew);
    assert!(w.state.tabs.values().all(|t| t.url != "https://pin.test/"));
    check_invariants(&w.state);
}

#[test]
fn deleting_the_last_regular_tabs_keeps_another_profiles_active_pin() {
    let mut w = World::new();
    let gone = w.create_profile("Gone");
    let kept = w.create_profile("Kept");
    let window = open_in(&mut w, &gone, "https://gone.test/");
    show_only_a_pin(&mut w, &window, &kept, "https://pin.test/");
    let key = w.state.tabs[&w.active(&window)].history_key();
    close_window(&mut w, window);
    let entry = w.state.closed.windows.last().unwrap();
    assert!(entry.last_window && entry.active_pin.is_some() && !entry.tabs.is_empty());
    delete(&mut w, &gone);
    let back = w.act(Action::OpenLastWindowOrNew).window.unwrap();
    assert_eq!(w.active_url(&back), "https://pin.test/");
    assert_eq!(w.state.tabs[&w.active(&back)].history_key(), key);
    check_invariants(&w.state);
}

#[derive(Clone, Copy, Debug)]
enum Primary {
    Whole,
    Truncated,
    Corrupt,
}

fn restart(w: &mut World, primary: Primary) {
    let saved = w.state.session_json();
    let bytes = saved.as_bytes();
    let body = match primary {
        Primary::Whole => bytes,
        Primary::Truncated => &bytes[..bytes.len() / 2],
        Primary::Corrupt => b"invalid",
    };
    let expected = match primary {
        Primary::Whole => SessionSource::Primary,
        _ => SessionSource::Backup {
            name: "session-recovery.json".into(),
            age_days: 0,
        },
    };
    let (_dir, data) = data_dir_with(&[(SESSION, body), ("session-recovery.json", bytes)]);
    w.now += 60_000;
    let loaded = load(&data, LoadOptions::default(), w.now, |d| {
        BrowserState::hydrate(d, w.now)
    });
    assert_eq!(loaded.report.source, expected);
    assert_eq!(loaded.report.dropped_rows, 0);
    w.state = loaded.value;
    w.ids = IdGen::with_launch("relaunch");
    check_invariants(&w.state);
}

fn round_trip(w: &mut World, source: &WindowId, tab: &TabId, sleep: bool, reopen: bool) {
    if sleep {
        w.act(Action::SleepTabs {
            tabs: vec![tab.clone()],
        });
        assert!(w.state.tabs[tab].page.is_asleep());
    } else {
        w.act(Action::UpdatePage {
            tab: tab.clone(),
            update: PageUpdate {
                loading: Some(true),
                can_go_back: Some(true),
                can_go_forward: Some(true),
                ..PageUpdate::default()
            },
        });
        assert!(w.state.tabs[tab].live.loading);
    }
    let torn = w
        .act(Action::TearOffTabs {
            tabs: vec![tab.clone()],
            frame: None,
        })
        .window
        .unwrap();
    assert_eq!(w.active(&torn), *tab);
    check_invariants(&w.state);
    if !sleep {
        let live = &w.state.tabs[tab].live;
        assert!(live.loading && live.can_go_back && live.can_go_forward);
    }
    let moved = if reopen {
        w.act(Action::FocusWindow {
            window: source.clone(),
        });
        close_window(w, torn);
        assert!(!w.state.closed.windows.last().unwrap().last_window);
        let back = w.act(Action::ReopenClosed { window: None }).window.unwrap();
        w.active(&back)
    } else {
        tab.clone()
    };
    w.act(Action::MoveTabsBehind {
        tabs: vec![moved.clone()],
        window: source.clone(),
        before: None,
    });
    assert_eq!(w.state.tabs[&moved].history_key(), *tab);
    assert_eq!(w.state.tabs[&moved].window_id, *source);
    assert_eq!(w.state.windows.len(), 1);
    check_invariants(&w.state);
}

#[test]
fn last_window_pin_survives_every_order_of_deletion_and_recovery_after_a_tear_off() {
    for primary in [Primary::Whole, Primary::Truncated, Primary::Corrupt] {
        for bits in 0..16 {
            let (sleep, reopen, last, delete_first) =
                (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
            let mut w = World::new();
            w.set_setting("restoreSession", true);
            let home = w.default_profile();
            let gone = w.create_profile("Gone");
            let kept = w.create_profile("Kept");
            let window = open_in(&mut w, &gone, "https://gone.test/");
            let tab = w.active(&window);
            show_only_a_pin(&mut w, &window, &kept, "https://pin.test/");
            let pin = w.active(&window);
            round_trip(&mut w, &window, &tab, sleep, reopen);
            w.act(Action::ActivateTab { tab: pin.clone() });
            if !last {
                open_in(&mut w, &home, "https://home.test/");
            }
            close_window(&mut w, window);
            assert_eq!(w.state.closed.windows.last().unwrap().last_window, last);
            if delete_first {
                delete(&mut w, &gone);
            }
            restart(&mut w, primary);
            if !delete_first {
                delete(&mut w, &gone);
            }
            assert_eq!(
                w.state.closed.windows.len(),
                usize::from(last),
                "{primary:?} {bits}"
            );
            let back = w.act(Action::OpenLastWindowOrNew).window.unwrap();
            if last {
                assert_eq!(w.active_url(&back), "https://pin.test/");
                assert_eq!(
                    w.state.tabs[&w.active(&back)].page.pending_restore(),
                    Some(pin.as_str())
                );
            } else {
                assert_eq!(w.active_url(&back), "https://home.test/");
            }
            assert!(w.state.closed.windows.is_empty());
            assert!(w.state.tabs.values().all(|t| t.profile_id != gone));
            check_invariants(&w.state);
        }
    }
}
