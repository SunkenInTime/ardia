use super::*;
use ardia_state::actions::NewTab;
use ardia_state::ids::IdGen;
use ardia_state::persistence::session::{LoadOptions, SessionData};
use ardia_state::settings::SettingsPatch;

fn act(state: &mut BrowserState, ids: &IdGen, action: Action) {
    state.apply(action, 2, ids).expect("action");
}

fn browser() -> (BrowserState, IdGen) {
    let ids = IdGen::with_launch("undo");
    let mut state = BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 1);
    act(
        &mut state,
        &ids,
        Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: Some("https://a.example".into()),
            frame: None,
        },
    );
    (state, ids)
}

#[test]
fn an_open_find_bar_in_a_peek_keeps_undo_and_redo_off_the_tabs() {
    let (mut state, ids) = browser();
    act(
        &mut state,
        &ids,
        Action::UpdateSettings {
            patch: SettingsPatch::new().set("undoReopensClosedTab", true),
            from_sync: false,
        },
    );
    let window = state.window_order[0].clone();
    let source = state
        .active_tab(window.as_str())
        .map(|tab| tab.id.clone())
        .expect("a tab under the peek");
    let peek = state
        .apply(
            Action::OpenPeek {
                window: window.clone(),
                url: "https://peek.example/".into(),
                source: Some(source.clone()),
            },
            2,
            &ids,
        )
        .expect("peek")
        .tab
        .expect("a peek tab");
    assert!(state.shown_peek(window.as_str()).is_some());
    assert!(history_key_acts_on_tabs(&state, false, true, true));
    act(
        &mut state,
        &ids,
        Action::SetFind {
            tab: peek,
            find: ardia_state::tabs::FindState {
                open: true,
                ..Default::default()
            },
        },
    );
    assert!(
        state
            .tab(source.as_str())
            .is_some_and(|tab| !tab.live.find.open),
        "the tab under the peek has no Find bar"
    );
    assert!(!history_key_acts_on_tabs(&state, false, true, true));
    assert!(!history_key_acts_on_tabs(&state, false, false, true));
}

#[test]
fn undo_reopens_a_tab_only_when_asked_and_nothing_edits_text() {
    let (mut state, ids) = browser();
    assert!(!history_key_acts_on_tabs(&state, false, false, true));
    act(
        &mut state,
        &ids,
        Action::UpdateSettings {
            patch: SettingsPatch::new().set("undoReopensClosedTab", true),
            from_sync: false,
        },
    );
    assert!(history_key_acts_on_tabs(&state, false, false, true));
    assert!(!history_key_acts_on_tabs(&state, true, false, true));
    assert!(!history_key_acts_on_tabs(&state, false, false, false));
    let window = state.window_order[0].clone();
    act(
        &mut state,
        &ids,
        Action::SetCommandBar {
            window,
            state: ardia_state::windows::CommandBarState {
                open: true,
                ..Default::default()
            },
        },
    );
    assert!(!history_key_acts_on_tabs(&state, false, false, true));
    assert!(!history_key_acts_on_tabs(&state, false, true, true));
    let window = state.window_order[0].clone();
    act(
        &mut state,
        &ids,
        Action::NewTab {
            window: window.clone(),
            tab: NewTab::default(),
        },
    );
    act(
        &mut state,
        &ids,
        Action::SetCommandBar {
            window,
            state: ardia_state::windows::CommandBarState {
                open: true,
                ..Default::default()
            },
        },
    );
    assert!(history_key_acts_on_tabs(&state, false, true, true));
    assert!(!history_key_acts_on_tabs(&state, false, false, true));
}

fn open(state: &mut BrowserState, ids: &IdGen, url: &str) -> ardia_state::TabId {
    let window = state.window_order[0].clone();
    let tab = NewTab {
        url: Some(url.into()),
        ..NewTab::default()
    };
    state
        .apply(Action::NewTab { window, tab }, 2, ids)
        .expect("tab")
        .tab
        .expect("id")
}

fn close(tab: &ardia_state::TabId) -> Action {
    Action::CloseTabs {
        tabs: vec![tab.clone()],
        last_closes_window: true,
    }
}

fn reopen(state: &mut BrowserState, ids: &IdGen) -> Reopened {
    let window = Some(state.window_order[0].clone());
    state
        .apply(Action::ReopenClosed { window }, 2, ids)
        .expect("reopen")
        .reopened
        .expect("what came back")
}

fn two_reopened() -> (BrowserState, IdGen, KeyHistory) {
    let (mut state, ids) = browser();
    for url in ["https://b.example", "https://c.example"] {
        let tab = open(&mut state, &ids, url);
        act(&mut state, &ids, close(&tab));
    }
    let mut history = KeyHistory::default();
    for _ in 0..2 {
        history.reopened(&[], reopen(&mut state, &ids), Vec::new());
    }
    (state, ids, history)
}

#[test]
fn redo_closes_what_undo_reopened_newest_first() {
    let (mut state, ids, mut history) = two_reopened();
    for left in [2, 1] {
        let redo = history.next_redo(&state).expect("redo");
        assert_eq!(history.redo.len(), left);
        history.forget_redo_after(&state, &redo);
        assert_eq!(history.redo.len(), left, "its own close keeps the history");
        assert_eq!(history.next_redo(&state), Some(redo.clone()));
        act(&mut state, &ids, redo);
    }
    assert!(history.next_redo(&state).is_none());
}

#[test]
fn another_close_ends_the_redo_history() {
    let (mut state, ids, mut history) = two_reopened();
    let other = open(&mut state, &ids, "https://d.example");
    history.forget_redo_after(&state, &close(&other));
    assert!(history.redo.is_empty());
}

#[test]
fn same_profile_drops_and_leaving_a_folder_are_remembered() {
    let (state, _) = browser();
    let window = state.window_order[0].clone();
    let tab = state.window(window.as_str()).expect("window").tab_ids[0].clone();
    let profile = state.tab(tab.as_str()).expect("tab").profile_id.clone();
    let drop = Action::DropTabsInProfile {
        tabs: vec![tab.clone()],
        profile,
        before: None,
        lane: ardia_state::actions::ProfileLane::Row,
    };
    assert!(Arrangement::touched_by(&state, &drop).is_some());
    let leave = Action::LeaveTileFolder { tabs: vec![tab] };
    assert!(Arrangement::touched_by(&state, &leave).is_some());
}

#[test]
fn a_reopened_pin_can_be_closed_again_before_its_page_loads() {
    let (mut state, ids) = browser();
    let tab = open(&mut state, &ids, "https://b.example");
    act(
        &mut state,
        &ids,
        Action::SetPin {
            tab: tab.clone(),
            pin: Some(ardia_state::model::TabPin::Row),
        },
    );
    act(&mut state, &ids, close(&tab));
    let mut history = KeyHistory::default();
    history.reopened(&[], reopen(&mut state, &ids), Vec::new());
    assert!(history.next_redo(&state).is_some());
}

#[test]
fn what_is_already_closed_does_not_hide_older_redos() {
    let (mut state, ids, mut history) = two_reopened();
    let Some(Redoable::Close(Reopened::Tab(newest), _)) = history.redo.back() else {
        panic!("a reopened tab");
    };
    let newest = newest.clone();
    act(
        &mut state,
        &ids,
        Action::SetPin {
            tab: newest.clone(),
            pin: Some(ardia_state::model::TabPin::Row),
        },
    );
    act(&mut state, &ids, close(&newest));
    assert!(history.next_redo(&state).is_some());
    assert_eq!(history.redo.len(), 1);
}

#[test]
fn sidebar_moves_go_back_and_forth_around_a_closed_tab() {
    let (mut state, ids) = browser();
    let window = state.window_order[0].clone();
    let first = state.window(window.as_str()).expect("window").tab_ids[0].clone();
    let second = state
        .apply(
            Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some("https://b.example".into()),
                    ..NewTab::default()
                },
            },
            2,
            &ids,
        )
        .expect("tab")
        .tab
        .expect("id");
    let start = Instant::now();
    let mut history = KeyHistory::default();
    let mut shapes = Vec::new();
    for (step, action) in [
        Action::SetPin {
            tab: first,
            pin: Some(ardia_state::model::TabPin::Row),
        },
        Action::CreateGroup {
            tabs: vec![second.clone()],
            name: "Folder".into(),
        },
    ]
    .into_iter()
    .enumerate()
    {
        let before = Arrangement::touched_by(&state, &action).expect("tracked");
        shapes.push(before.clone());
        act(&mut state, &ids, action);
        history.record(before, &state, start + ONE_GESTURE * 2 * step as u32);
    }
    let end = shapes[0].current(&state).expect("window");
    act(
        &mut state,
        &ids,
        Action::CloseTabs {
            tabs: vec![second.clone()],
            last_closes_window: false,
        },
    );
    assert!(history.next_move_back(&state).is_none());
    let back = state
        .apply(
            Action::ReopenClosed {
                window: Some(window),
            },
            2,
            &ids,
        )
        .expect("reopen")
        .reopened;
    let Some(Reopened::Tab(returned)) = back else {
        panic!("reopened {back:?}");
    };
    history.reopened(
        &[(second.clone(), returned.clone())],
        Reopened::Tab(returned.clone()),
        Vec::new(),
    );
    for expected in shapes.iter().rev() {
        let step = history.next_move_back(&state).expect("a move to undo");
        act(&mut state, &ids, step);
        history.moved_back();
        let mut expected = expected.clone();
        expected.rename_tab(&second, &returned);
        assert_eq!(expected.current(&state), Some(expected.clone()));
    }
    for _ in 0..2 {
        let step = history.next_redo(&state).expect("a move to redo");
        act(&mut state, &ids, step);
        history.moved_again(&state);
    }
    let mut end = end;
    end.rename_tab(&second, &returned);
    assert_eq!(end.current(&state), Some(end.clone()));
    assert!(matches!(
        history.next_redo(&state),
        Some(Action::CloseTabs { tabs, .. }) if tabs == [returned]
    ));
}

fn window(state: &mut BrowserState, ids: &IdGen) -> WindowId {
    let open = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: None,
        url: Some("https://home.example".into()),
        frame: None,
    };
    let opened = state.apply(open, 2, ids).expect("opens");
    opened.window.expect("a window")
}

fn open_in(state: &mut BrowserState, ids: &IdGen, window: &WindowId, url: Option<&str>) -> TabId {
    let tab = NewTab {
        url: url.map(Into::into),
        ..NewTab::default()
    };
    let window = window.clone();
    let opened = state.apply(Action::NewTab { window, tab }, 2, ids);
    opened.expect("opens").tab.expect("a tab")
}

fn folder_in(state: &BrowserState, window: &WindowId) -> ardia_state::GroupId {
    let mut folders = state.groups.values();
    let found = folders.find(|g| g.window_id == *window);
    found.expect("the folder").id.clone()
}

fn urls_in(state: &BrowserState, window: &WindowId) -> Vec<String> {
    let folders = state.groups.values().filter(|g| g.window_id == *window);
    let tabs = folders.flat_map(|g| &g.tab_ids);
    tabs.map(|t| state.tabs[t].url.clone()).collect()
}

fn shared_folder(pinned: bool) -> (BrowserState, IdGen, [WindowId; 2]) {
    let (mut state, ids) = browser();
    let settings = SettingsPatch::new()
        .set("shareTabsAcrossWindows", true)
        .set("undoReopensClosedTab", true);
    let settings = Action::UpdateSettings {
        patch: settings,
        from_sync: false,
    };
    act(&mut state, &ids, settings);
    let first = state.window_order[0].clone();
    let second = window(&mut state, &ids);
    let tabs = ["https://b.example", "https://c.example"]
        .map(|url| open_in(&mut state, &ids, &first, Some(url)));
    let group = Action::GroupTabs {
        tabs: tabs.to_vec(),
        name: "Folder".into(),
        pinned,
    };
    act(&mut state, &ids, group);
    (state, ids, [first, second])
}

fn undo(state: &mut BrowserState, ids: &IdGen, history: &mut KeyHistory, window: &WindowId) {
    let before = state.clone();
    let window = Some(window.clone());
    let made = state.apply(Action::ReopenClosed { window }, 3, ids);
    let made = made.expect("reopens");
    let reopened = made.reopened.expect("what came back");
    let came_back = tabs_that_came_back(&before, state, &reopened);
    history.reopened(&made.reopened_tabs, reopened, came_back);
}

#[test]
fn redo_leaves_a_page_that_was_added_to_the_folder_before_undo() {
    let (mut state, ids, [first, second]) = shared_folder(false);
    let blank = open_in(&mut state, &ids, &second, None);
    let group = folder_in(&state, &second);
    let tabs = vec![blank];
    act(&mut state, &ids, Action::AddToGroup { group, tabs });
    let group = folder_in(&state, &first);
    act(&mut state, &ids, Action::CloseGroup { group });
    let added = open_in(&mut state, &ids, &second, Some("https://added.example"));
    let group = folder_in(&state, &second);
    let tabs = vec![added];
    act(&mut state, &ids, Action::AddToGroup { group, tabs });
    assert_eq!(urls_in(&state, &first), ["https://added.example"]);
    let mut history = KeyHistory::default();
    undo(&mut state, &ids, &mut history, &first);
    assert_eq!(urls_in(&state, &first).len(), 3);
    let redo = history.next_redo(&state).expect("redo");
    history.forget_redo_after(&state, &redo);
    act(&mut state, &ids, redo);
    assert_eq!(urls_in(&state, &first), ["https://added.example"]);
    let left = urls_in(&state, &second);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.contains(&"https://added.example".to_owned()));
    assert!(left.contains(&String::new()), "the New Tab page stays");
}

#[test]
fn redo_leaves_a_page_that_stayed_open_when_its_pinned_folder_was_closed() {
    let (mut state, ids, [first, second]) = shared_folder(true);
    let group = folder_in(&state, &second);
    act(&mut state, &ids, Action::CloseGroup { group });
    act(&mut state, &ids, Action::CloseWindow { window: second });
    let open = |state: &BrowserState| {
        let tabs = state.tabs.values().filter(|t| t.page.has_page());
        let mut open: Vec<_> = tabs.map(|t| (t.id.clone(), t.url.clone())).collect();
        open.sort();
        open
    };
    let before = open(&state);
    assert!(before.iter().any(|(_, url)| url == "https://c.example"));
    let mut history = KeyHistory::default();
    loop {
        undo(&mut state, &ids, &mut history, &first);
        if state.groups.values().any(|g| g.pinned) {
            break;
        }
    }
    while let Some(redo) = history.next_redo(&state) {
        history.forget_redo_after(&state, &redo);
        act(&mut state, &ids, redo);
        history.redo.pop_back();
    }
    let after = open(&state);
    assert!(before.iter().all(|tab| after.contains(tab)), "{after:?}");
}

#[test]
fn redo_closes_a_folder_that_came_back_whole() {
    for pinned in [false, true] {
        let (mut state, ids, [first, _]) = shared_folder(pinned);
        let group = folder_in(&state, &first);
        act(&mut state, &ids, Action::CloseGroup { group });
        assert!(state.groups.is_empty(), "pinned {pinned}");
        let mut history = KeyHistory::default();
        undo(&mut state, &ids, &mut history, &first);
        let group = folder_in(&state, &first);
        let redo = history.next_redo(&state);
        assert_eq!(redo, Some(Action::CloseGroup { group }), "pinned {pinned}");
    }
}

#[test]
fn redo_that_leaves_a_pinned_folder_alone_closes_nothing_else() {
    let (mut state, ids, [first, second]) = shared_folder(true);
    let group = folder_in(&state, &second);
    act(&mut state, &ids, Action::CloseGroup { group });
    let older = open_in(&mut state, &ids, &first, Some("https://older.example"));
    let closed_later = state.apply(close(&older), 3, &ids);
    closed_later.expect("closes");
    let mut history = KeyHistory::default();
    undo(&mut state, &ids, &mut history, &first);
    undo(&mut state, &ids, &mut history, &second);
    let newest = history.redo.back();
    let is_folder = matches!(newest, Some(Redoable::Close(Reopened::Group(_), _)));
    assert!(is_folder, "the folder came back last");
    assert!(state.groups.values().all(|g| g.pinned));
    assert_eq!(urls_in(&state, &second).len(), 2);
    assert_eq!(history.next_redo(&state), None, "this press does nothing");
    let Some(Action::CloseTabs { tabs, .. }) = history.next_redo(&state) else {
        panic!("the next press closes the older tab");
    };
    assert_eq!(state.tabs[&tabs[0]].url, "https://older.example");
}
