use std::path::PathBuf;

use state::actions::{Action, NewTab};
use state::windows::WindowKind;

use crate::common::Harness;

#[test]
fn back_to_the_pinned_internal_page_stays_out_of_the_engine() {
    let h = Harness::new("hardening");
    let window = h.window();
    let tab = h
        .app
        .dispatch_action(Action::NewTab {
            window,
            tab: NewTab {
                url: Some("ardia://bookmarks".into()),
                pin: Some(state::model::TabPin::Row),
                ..NewTab::default()
            },
        })
        .unwrap()
        .tab
        .unwrap();
    h.pump();
    h.app
        .dispatch_action(Action::ActivateTab { tab: tab.clone() })
        .unwrap();
    h.app
        .dispatch_action(Action::Navigate {
            tab: tab.clone(),
            input: "https://away.example/".into(),
        })
        .unwrap();
    h.pump();
    assert_eq!(h.url(&tab), "https://away.example/");
    h.app.run_command("returnToPinnedUrl", None).unwrap();
    h.pump();
    assert_eq!(h.url(&tab), "ardia://bookmarks");
    assert_eq!(h.state().tab(tab.as_str()).unwrap().title, "Bookmarks");
    assert!(
        h.loads().iter().all(|url| !url.starts_with("ardia://")),
        "{:?}",
        h.loads()
    );
}

#[test]
fn files_chosen_for_a_closed_private_window_are_dropped() {
    let h = Harness::new("hardening");
    h.app
        .dispatch_action(Action::OpenWindow {
            kind: WindowKind::Incognito,
            profile: None,
            url: Some("https://private.example/".into()),
            frame: None,
        })
        .unwrap();
    h.pump();
    let private = h.windows(WindowKind::Incognito)[0].clone();
    h.app
        .dispatch_action(Action::CloseWindow {
            window: private.clone(),
        })
        .unwrap();
    h.pump();
    assert!(h.state().window(private.as_str()).is_none());
    let before = h.state().tabs.len();
    h.app.open_chosen_files(
        Some(&private),
        true,
        vec![PathBuf::from("/tmp/secret.html")],
    );
    h.pump();
    assert_eq!(h.state().tabs.len(), before);
    assert!(
        h.state()
            .tabs
            .values()
            .all(|tab| !tab.url.starts_with("file://")),
        "a private window's file never opens in a regular one"
    );
}

#[test]
#[cfg(unix)]
fn files_for_a_closed_regular_window_open_in_the_front_window_as_before() {
    let h = Harness::new("hardening");
    let front = h.window();
    let gone = state::WindowId::new("w-gone");
    h.app.open_chosen_files(
        Some(&gone),
        false,
        vec![PathBuf::from("/tmp/a.html"), PathBuf::from("/tmp/b.html")],
    );
    h.pump();
    let active = h.state().active_tab(front.as_str()).unwrap().url.clone();
    assert_eq!(active, "file:///tmp/b.html", "the last file comes forward");
    assert!(
        h.state()
            .tabs
            .values()
            .any(|tab| tab.url == "file:///tmp/a.html")
    );
}

#[test]
fn move_pinned_tab_to_top_apps_only_moves_a_pinned_row() {
    let h = Harness::new("hardening");
    let window = h.window();
    let tab = h
        .app
        .dispatch_action(Action::NewTab {
            window,
            tab: NewTab {
                url: Some("https://row.example/".into()),
                ..NewTab::default()
            },
        })
        .unwrap()
        .tab
        .unwrap();
    h.pump();
    h.app
        .dispatch_action(Action::ActivateTab { tab: tab.clone() })
        .unwrap();
    assert!(!h.app.command_enabled("togglePin", Some("tile")));
    h.app.run_command("togglePin", Some("tile")).unwrap();
    assert_eq!(h.state().tab(tab.as_str()).unwrap().pin, None);
    h.app.run_command("togglePinnedRow", None).unwrap();
    h.pump();
    assert!(h.app.command_enabled("togglePin", Some("tile")));
    h.app.run_command("togglePin", Some("tile")).unwrap();
    h.pump();
    assert!(
        h.state()
            .tab(tab.as_str())
            .unwrap()
            .pin
            .as_ref()
            .is_some_and(|pin| pin.is_tile())
    );
}

#[test]
fn the_tabs_menu_says_move_out_of_pinned_for_a_pinned_tab_and_unpins_a_tile() {
    let h = Harness::new("hardening");
    let window = h.window();
    let tab = h
        .app
        .dispatch_action(Action::NewTab {
            window,
            tab: NewTab {
                url: Some("https://pinned.example/".into()),
                ..NewTab::default()
            },
        })
        .unwrap()
        .tab
        .unwrap();
    h.pump();
    h.app
        .dispatch_action(Action::ActivateTab { tab: tab.clone() })
        .unwrap();
    let retitled = |h: &Harness| {
        let title = h
            .app
            .menu_marks(&h.state())
            .title("togglePinnedRow", None)
            .map(str::to_owned);
        title.filter(|title| !title.starts_with("Move to Pinned in "))
    };
    assert_eq!(retitled(&h), None);
    h.app.run_command("togglePinnedRow", None).unwrap();
    h.pump();
    assert!(
        h.state()
            .tab(tab.as_str())
            .unwrap()
            .pin
            .as_ref()
            .is_some_and(|pin| !pin.is_tile())
    );
    assert_eq!(retitled(&h).as_deref(), Some("Move out of Pinned"));
    h.app.run_command("togglePinnedRow", None).unwrap();
    h.pump();
    assert_eq!(h.state().tab(tab.as_str()).unwrap().pin, None);
    assert_eq!(retitled(&h), None);
    h.app.run_command("togglePin", None).unwrap();
    h.pump();
    assert!(
        h.state()
            .tab(tab.as_str())
            .unwrap()
            .pin
            .as_ref()
            .is_some_and(|pin| pin.is_tile())
    );
    assert_eq!(retitled(&h).as_deref(), Some("Move out of Pinned"));
    h.app.run_command("togglePinnedRow", None).unwrap();
    h.pump();
    assert_eq!(
        h.state().tab(tab.as_str()).unwrap().pin,
        None,
        "a tile is unpinned, not made a row"
    );
}
