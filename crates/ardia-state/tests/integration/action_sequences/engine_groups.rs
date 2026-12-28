use super::*;
use ardia_state::json::Fields;
use std::collections::BTreeMap;

type Step = (Op, bool);
type Key = (ProfileId, String);

const SHARE: u8 = 4;
const STOP_SHARING: u8 = 18;

fn step() -> impl Strategy<Value = Step> {
    let n = any::<u8>();
    let some = || proptest::collection::vec(any::<u8>(), 1..4);
    let maybe = || proptest::option::of(any::<u8>());
    let op = prop_oneof![
        5 => some().prop_map(Op::Group),
        4 => n.prop_map(Op::CloseGroup),
        5 => maybe().prop_map(Op::Reopen),
        3 => (n, maybe()).prop_map(|(e, w)| Op::RestoreClosed(e, w)),
        4 => (n, n).prop_map(|(g, w)| Op::MoveGroupToWindow(g, w)),
        2 => (n, some(), maybe()).prop_map(|(w, ts, b)| Op::MoveTabs(w, ts, b)),
        2 => Just(Op::OpenWindow(0, true)),
        1 => n.prop_map(Op::CloseWindow),
        2 => n.prop_map(Op::Ungroup),
        2 => (n, n).prop_map(|(g, t)| Op::AddToGroup(g, t)),
        2 => (n, any::<bool>()).prop_map(|(g, on)| Op::PinGroup(g, on)),
        2 => Just(Op::Settings(SHARE)),
        1 => Just(Op::Settings(STOP_SHARING)),
        2 => (n, n, 0u8..4).prop_map(|(t, a, side)| Op::DropIntoSplit(t, a, side)),
        2 => n.prop_map(Op::Unsplit),
        2 => sidebar_move().prop_map(|op| Op::Rearrange(Box::new(op))),
        2 => n.prop_map(Op::Activate),
        2 => (n, any::<bool>()).prop_map(|(t, audible)| Op::Commit(t, audible)),
        12 => op(),
    ];
    (op, proptest::bool::weighted(0.75))
}

fn engine_groups(s: &BrowserState) -> BTreeMap<Key, BTreeSet<String>> {
    let mut found: BTreeMap<Key, BTreeSet<String>> = BTreeMap::new();
    let mut note = |profile: &ProfileId, key: &str, token: &str| {
        let key = (profile.clone(), key.to_owned());
        found.entry(key).or_default().insert(token.to_owned());
    };
    for g in s.groups.values() {
        if let Some(token) = g.chromium_group_id() {
            note(&g.profile_id, g.pin_key(), token);
        }
    }
    let saved = |extra: &Fields, list: &str, id: &str| {
        let value = extra.get(list)?.get(id)?.as_str()?;
        Some(value.to_owned())
    };
    for c in s.closed.groups.iter().chain(&s.closed.deleted_groups) {
        let nested = c.nested.iter().map(|g| &g.id);
        for id in std::iter::once(&c.group.id).chain(nested) {
            let key = saved(&c.extra, "pinKeys", id.as_str());
            if let Some(token) = saved(&c.extra, "chromiumGroupIds", id.as_str()) {
                let key = key.unwrap_or_else(|| id.to_string());
                note(&c.tabs[0].profile_id, &key, &token);
            }
        }
    }
    for c in &s.closed.windows {
        for g in &c.groups {
            let Some(first) = g.tab_indexes.first() else {
                continue;
            };
            if let Some(token) = saved(&c.extra, "chromiumGroupIds", g.id.as_str()) {
                let profile = &c.tabs[*first].snapshot.profile_id;
                note(profile, g.id.as_str(), &token);
            }
        }
    }
    found
}

fn folder_with_two_groups(s: &BrowserState) -> Option<(Key, BTreeSet<String>)> {
    let mut found = engine_groups(s).into_iter();
    found.find(|(_, tokens)| tokens.len() > 1)
}

fn link(w: &mut World, group: GroupId, token: String) {
    let patch = GroupPatch {
        chromium_group_id: Some(token),
        ..GroupPatch::default()
    };
    w.act(Action::UpdateGroup { group, patch });
}

fn sharing_windows() -> World {
    let mut w = World::new();
    w.open();
    w.open();
    w.set_setting("shareTabsAcrossWindows", true);
    w
}

fn only_new_folders_are_linked(steps: &[Step]) -> Result<(), TestCaseError> {
    let mut w = sharing_windows();
    for (at, (op, linked)) in steps.iter().enumerate() {
        let Some(action) = action(&w.state, op) else {
            continue;
        };
        let makes_a_folder = matches!(
            action,
            Action::CreateGroup { .. } | Action::GroupTabs { .. }
        );
        let shown = format!("{action:?}");
        let Ok(done) = w.try_act(action) else {
            continue;
        };
        let made = done.group.filter(|_| makes_a_folder && *linked);
        if let Some(group) = made.filter(|g| w.state.groups.contains_key(g)) {
            link(&mut w, group, format!("group {at}"));
        }
        let twice = folder_with_two_groups(&w.state);
        prop_assert!(twice.is_none(), "{:?} after {}", twice, shown);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: std::env::var("ARDIA_STATE_CASES").ok().and_then(|n| n.parse().ok()).unwrap_or(400), max_shrink_iters: 4000, ..ProptestConfig::default() })]

    #[test]
    fn copies_of_a_folder_never_belong_to_two_engine_groups(steps in proptest::collection::vec(step(), 1..70)) {
        only_new_folders_are_linked(&steps)?;
    }
}

#[test]
fn a_second_engine_group_is_noticed_on_an_open_copy_and_on_a_closed_one() {
    for closed in [false, true] {
        let mut w = sharing_windows();
        let windows = w.state.window_order.clone();
        let tab = w.open_tab(&windows[0], "https://one.example/");
        let made = w.act(Action::CreateGroup {
            tabs: vec![tab],
            name: "Folder".into(),
        });
        let first = made.group.expect("a folder");
        link(&mut w, first.clone(), "first".into());
        let mut copies = w.state.groups.values();
        let copy = copies.find(|g| g.window_id == windows[1]);
        let copy = copy.expect("a copy").id.clone();
        let blank = w.act(Action::NewTab {
            window: windows[1].clone(),
            tab: NewTab::default(),
        });
        w.act(Action::AddToGroup {
            group: copy.clone(),
            tabs: vec![blank.tab.expect("a New Tab page")],
        });
        if closed {
            w.act(Action::CloseGroup { group: first });
        }
        assert_eq!(folder_with_two_groups(&w.state), None);
        link(&mut w, copy, "second".into());
        let noticed = folder_with_two_groups(&w.state);
        assert!(noticed.is_some(), "closed: {closed}");
    }
}

#[test]
fn a_folder_of_a_closed_window_counts_for_its_own_profile() {
    let mut w = World::new();
    let window = w.open();
    w.open();
    let tab = w.open_tab(&window, "https://one.example/");
    let made = w.act(Action::CreateGroup {
        tabs: vec![tab],
        name: "Folder".into(),
    });
    let folder = made.group.expect("a folder");
    link(&mut w, folder, "first".into());
    let open = engine_groups(&w.state);
    let work = w.create_profile("Work");
    w.act(Action::SwitchProfile {
        window: window.clone(),
        profile: work.clone(),
    });
    w.act(Action::CloseWindow { window });
    assert!(w.state.groups.is_empty());
    let closed = w.state.closed.windows.iter().next_back();
    let shown = &closed.expect("the closed window").window.profile_id;
    assert_eq!(shown.as_ref(), Some(&work));
    assert_eq!(engine_groups(&w.state), open);
}
