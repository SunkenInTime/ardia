use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{Value, json};
use state::actions::{Action, GroupPatch, PageUpdate, ProfilePatch};
use state::groups::{MAX_GROUP_DEPTH, TabGroup, pinned_group_members};
use state::model::TabPin;
use state::settings::SettingsPatch;
use state::sync_engine::IndexSet;
use state::sync_engine::scope::{Adapter, ApplyRecords, ExtractContext, ScopeState, SyncRecord};
use state::tabs::Tab;
use state::{BrowserState, GroupId, TabId, WindowId};

use super::apply::pinned_state;
use super::ids::Ids;
use super::{PIN_GROUP, PIN_HOME, PIN_NEST_GROUP, PIN_NEST_TAB, PIN_TAB};
use crate::rebase_tests::default_profile;
use crate::tests::{Mac, edit, mac, open_page as open, open_win, pstr, settle, tmp};

const MAIL: &str = "https://mail.example/";
const DOCS: &str = "https://docs.example/";
const NEWS: &str = "https://news.example/";
const CHANGED: &str = "https://changed.example/";
const OTHER: &str = "https://other.example/";

fn pin_and_folder(m: &Mac) {
    let window = open_win(&m.store, &default_profile(), Some(OTHER));
    let tab = open(m, &window, MAIL);
    let pin = Some(TabPin::Row);
    edit(m, Action::SetPin { tab, pin });
    let group = Action::GroupTabs {
        tabs: vec![open(m, &window, DOCS)],
        name: "Work".into(),
        pinned: true,
    };
    edit(m, group);
}

fn folder_inside_work(m: &Mac) {
    let s = m.store.snapshot();
    let work = s.groups.values().find(|g| g.pinned).unwrap();
    let group = Action::GroupTabs {
        tabs: vec![open(m, &work.window_id, NEWS)],
        name: "Inside".into(),
        pinned: true,
    };
    let made = m.store.dispatch(group).unwrap();
    let group = made.group.unwrap();
    let parent = Some(work.id.clone());
    let nest = Action::MoveGroup {
        group,
        before: None,
        pinned: true,
        parent,
    };
    edit(m, nest);
}

fn pins(s: &BrowserState) -> Vec<String> {
    let members = pinned_group_members(&s.groups);
    let pinned = |id: &TabId, pin: bool| pin || members.contains(id);
    let mut seen = BTreeSet::new();
    let mut pins = Vec::new();
    for t in s.tabs.values().filter(|t| pinned(&t.id, t.pin.is_some())) {
        if seen.insert(t.pin_key()) {
            let groups = s.groups.values().filter(|g| g.pinned);
            let holding = groups.filter(|g| g.tab_ids.contains(&t.id));
            let folder = holding.min_by_key(|g| g.tab_ids.len());
            let folder = folder.map_or("", |g| g.name.as_str());
            pins.push(format!("{folder} {}", t.pin_home()));
        }
    }
    pins.sort();
    pins
}

struct Joined {
    macs: [Mac; 3],
    _folders: [tempfile::TempDir; 2],
}

fn pinned_tab(m: &Mac, home: &str) -> TabId {
    let s = m.store.snapshot();
    let members = pinned_group_members(&s.groups);
    let pinned = s
        .tabs
        .values()
        .filter(|t| t.pin.is_some() || members.contains(&t.id));
    let mut mine = pinned.filter(|t| t.pin_home() == home);
    mine.next().expect(home).id.clone()
}

fn change_mail_and_work(m: &Mac) {
    let tab = pinned_tab(m, MAIL);
    let url = Some(CHANGED.to_owned());
    edit(m, Action::SetPinnedUrl { tab, url });
    rename_work(m);
}

fn rename_work(m: &Mac) {
    let s = m.store.snapshot();
    let mut folders = s.groups.values();
    let work = folders.find(|g| g.pinned && g.name == "Work");
    let group = work.expect("Work came along").id.clone();
    let patch = GroupPatch {
        name: Some("Team".into()),
        ..GroupPatch::default()
    };
    edit(m, Action::UpdateGroup { group, patch });
}

fn change_docs(m: &Mac) {
    let tab = pinned_tab(m, DOCS);
    let url = Some(CHANGED.to_owned());
    edit(m, Action::SetPinnedUrl { tab, url });
}

fn move_mail_into_a_folder(m: &Mac) {
    let group = Action::GroupTabs {
        tabs: vec![pinned_tab(m, MAIL)],
        name: "Later".into(),
        pinned: true,
    };
    edit(m, group);
}

fn third_computer_joins(while_away: impl Fn(&[Mac; 3])) -> Joined {
    let folders = [tmp(), tmp()];
    let [first, second] = folders.each_ref().map(|folder| pstr(folder.path()));
    let macs = [mac("pc-a"), mac("pc-b"), mac("pc-c")];
    let [a, b, c] = &macs;
    for m in [a, b] {
        pin_and_folder(m);
        folder_inside_work(m);
    }
    open_win(&c.store, &default_profile(), Some(OTHER));
    b.engine.turn_on(&first).unwrap();
    b.cycles(2);
    c.engine.enter_phrase(&first, &b.words()).unwrap();
    settle(&[c, b]);
    b.engine.stop(false);
    c.engine.stop(false);
    while_away(&macs);
    a.engine.turn_on(&second).unwrap();
    a.cycles(2);
    b.engine.enter_phrase(&second, &a.words()).unwrap();
    settle(&[b, a]);
    c.engine.enter_phrase(&second, &a.words()).unwrap();
    settle(&[c, b, a]);
    Joined {
        macs,
        _folders: folders,
    }
}

#[test]
fn what_a_computer_changed_before_it_joins_last_replaces_nothing_and_doubles_nothing() {
    type Change = fn(&Mac);
    let work = format!("Work {DOCS}");
    let inside = format!("Inside {NEWS}");
    let nothing: Change = |_| ();
    let cases: [(&str, Change, Vec<String>); 4] = [
        (
            "nothing",
            nothing,
            vec![format!(" {MAIL}"), inside.clone(), work.clone()],
        ),
        (
            "changed",
            change_mail_and_work,
            vec![
                format!(" {CHANGED}"),
                format!(" {MAIL}"),
                inside.clone(),
                format!("Team {DOCS}"),
            ],
        ),
        (
            "moved",
            move_mail_into_a_folder,
            vec![inside, format!("Later {MAIL}"), work],
        ),
        (
            "changed in a renamed folder",
            |m| {
                rename_work(m);
                change_docs(m);
            },
            vec![
                format!(" {MAIL}"),
                format!("Inside {NEWS}"),
                format!("Team {CHANGED}"),
                format!("Team {DOCS}"),
            ],
        ),
    ];
    for (name, change, want) in cases {
        let all = third_computer_joins(|macs| change(&macs[2]));
        for m in &all.macs {
            assert_eq!(pins(&m.store.snapshot()), want, "{name}, {}", m.name);
        }
    }
}

#[test]
fn a_folder_with_another_name_and_other_pages_is_another_folder() {
    const PLAN: &str = "https://plan.example/";
    let all = third_computer_joins(|macs| {
        let c = &macs[2];
        change_mail_and_work(c);
        let s = c.store.snapshot();
        let team = s.groups.values().find(|g| g.name == "Team").unwrap();
        let tabs = vec![open(c, &team.window_id, PLAN)];
        let group = team.id.clone();
        edit(c, Action::DropIntoGroup { group, tabs });
        for home in [NEWS, NEWS, DOCS] {
            let tabs = vec![pinned_tab(c, home)];
            edit(c, Action::RemoveFromGroups { tabs });
        }
        let left = [format!(" {CHANGED}"), format!("Team {PLAN}")];
        assert_eq!(pins(&c.store.snapshot()), left);
    });
    let want = [
        format!(" {CHANGED}"),
        format!(" {MAIL}"),
        format!("Inside {NEWS}"),
        format!("Team {PLAN}"),
        format!("Work {DOCS}"),
    ];
    for m in &all.macs {
        assert_eq!(pins(&m.store.snapshot()), want, "{}", m.name);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Synced,
    Removed,
    NeverSynced,
}

fn scope_of(records: &[(String, Value)]) -> ScopeState {
    let mut scope = ScopeState::default();
    for (key, v) in records {
        let record = SyncRecord {
            h: "0000000000002-0000-other".into(),
            v: v.clone(),
            o: ("other".into(), 2),
        };
        scope.records.insert(key.clone(), record);
        if key.starts_with(PIN_HOME) || key.starts_with(super::PIN_ROW) {
            scope.base.insert(key.clone(), v.to_string());
        }
    }
    scope
}

fn synced(s: &BrowserState, records: &[(String, Value)], changed: &[String]) -> BrowserState {
    let left = super::removed_pins::LeftOver::default();
    synced_with(s, records, changed, &left)
}

fn synced_with(
    s: &BrowserState,
    records: &[(String, Value)],
    changed: &[String],
    left: &super::removed_pins::LeftOver,
) -> BrowserState {
    applied_with(s, records, changed, left).0
}

fn applied_with(
    s: &BrowserState,
    records: &[(String, Value)],
    changed: &[String],
    left: &super::removed_pins::LeftOver,
) -> (BrowserState, Vec<super::open_copies::OpenTab>) {
    let scope = scope_of(records);
    let held = || false;
    let records = ApplyRecords::new(&scope, 2, 0, true, &held);
    let visible = scope.visible("pin");
    let changed: IndexSet<String> = changed.iter().cloned().collect();
    let known = (left, &super::told_pages::HeldPages::default());
    let applied = pinned_state(s, &default_profile(), &visible, &changed, &records, known);
    let applied = applied.expect("a window to put pins in");
    (applied.state, applied.open_elsewhere)
}

fn one_pin_with_another_key() -> (BrowserState, TabId) {
    let m = mac("pc-held");
    let window = open_win(&m.store, &default_profile(), Some(OTHER));
    let tab = open(&m, &window, MAIL);
    let pin = Some(TabPin::Row);
    let id = tab.clone();
    edit(&m, Action::SetPin { tab, pin });
    let mut s = (*m.store.snapshot()).clone();
    let tabs = Arc::make_mut(&mut s.tabs);
    Arc::make_mut(tabs.get_mut(&id).unwrap()).pin_key = Some("held".into());
    (s, id)
}

fn held_record(held: Held, prefix: &str, value: Value) -> Vec<(String, Value)> {
    let key = format!("{prefix}held");
    match held {
        Held::Synced => vec![(key, value)],
        Held::Removed => vec![(key, Value::Null)],
        Held::NeverSynced => Vec::new(),
    }
}

#[test]
fn a_pin_under_an_old_key_reuses_a_tab_only_if_the_pin_it_holds_was_removed() {
    for held in [Held::Synced, Held::Removed, Held::NeverSynced] {
        let (s, id) = one_pin_with_another_key();
        let pin = |url: &str| json!({"u": url, "ti": "Page", "pos": "a0"});
        let arrives = format!("{PIN_TAB}{id}");
        let mut records = held_record(held, PIN_TAB, pin(MAIL));
        records.push((arrives.clone(), pin(CHANGED)));
        let after = synced(&s, &records, &[arrives]);
        let pinned = after.tabs.values().filter(|t| t.pin.is_some());
        let keys: BTreeSet<&str> = pinned.map(|t| t.pin_key()).collect();
        if held == Held::Removed {
            assert_eq!(keys.len(), 1, "{held:?}: {keys:?}");
        } else {
            assert_eq!(keys, BTreeSet::from(["held", id.as_str()]), "{held:?}");
            assert_eq!(after.tabs[&id].pin_home(), MAIL, "{held:?}");
        }
    }
}

#[test]
fn a_pin_under_an_old_key_with_the_same_address_is_the_same_pin() {
    let (s, id) = one_pin_with_another_key();
    let pin = json!({"u": MAIL, "ti": "Mail", "pos": "a0"});
    let arrives = format!("{PIN_TAB}{id}");
    let records = [
        (format!("{PIN_TAB}held"), pin.clone()),
        (arrives.clone(), pin),
    ];
    let after = synced(&s, &records, &[arrives]);
    let pinned = after.tabs.values().filter(|t| t.pin.is_some());
    assert_eq!(pinned.count(), 1);
}

#[test]
fn a_pin_under_an_old_key_keeps_its_address_when_its_folder_is_gone() {
    let (s, id) = one_pin_with_another_key();
    let arrives = format!("{PIN_TAB}{id}");
    let records = [
        (format!("{PIN_TAB}held"), json!({"u": MAIL, "pos": "a0"})),
        (
            arrives.clone(),
            json!({"u": CHANGED, "g": "gone", "pos": "a0"}),
        ),
        (format!("{PIN_GROUP}gone"), Value::Null),
        (format!("{PIN_HOME}{id}"), json!(MAIL)),
    ];
    let after = synced(&s, &records, &[arrives]);
    assert_eq!(after.tabs[&id].pin_home(), MAIL);
    assert_eq!(after.tabs.values().filter(|t| t.pin.is_some()).count(), 1);
}

#[test]
fn a_page_in_a_folder_that_was_browsed_on_from_is_still_the_same_pin() {
    let (s, group, docs) = one_folder_with_another_key();
    let mut s = s;
    let tabs = Arc::make_mut(&mut s.tabs);
    Arc::make_mut(tabs.get_mut(&docs).unwrap()).pin_key = Some("page".into());
    let folder = json!({"n": "Work", "pos": "a1"});
    let page = |url: &str| json!({"u": url, "ti": "Docs", "pos": "a0", "g": "held"});
    let arrives = format!("{PIN_TAB}{docs}");
    let records = [
        (format!("{PIN_GROUP}held"), folder),
        (format!("{PIN_TAB}page"), page(DOCS)),
        (arrives.clone(), page("https://docs.example/read/7")),
        (format!("{PIN_HOME}{docs}"), json!(DOCS)),
    ];
    let after = synced(&s, &records, &[arrives]);
    assert_eq!(after.groups[&group].tab_ids, [docs]);
}

#[test]
fn a_page_in_a_folder_goes_by_its_saved_address_and_any_other_pin_by_its_own() {
    for in_folder in [true, false] {
        let (mut s, _, docs) = one_folder_with_another_key();
        let tabs = Arc::make_mut(&mut s.tabs);
        Arc::make_mut(tabs.get_mut(&docs).unwrap()).pin_key = Some("page".into());
        let member = |url: &str| json!({"u": url, "ti": "Docs", "pos": "a0", "g": "held"});
        let (url, saved) = if in_folder {
            (DOCS, CHANGED)
        } else {
            (CHANGED, DOCS)
        };
        let mut arriving = member(url);
        if !in_folder {
            arriving["g"] = Value::Null;
        }
        let arrives = format!("{PIN_TAB}{docs}");
        let records = [
            (
                format!("{PIN_GROUP}held"),
                json!({"n": "Work", "pos": "a1"}),
            ),
            (format!("{PIN_TAB}page"), member(DOCS)),
            (arrives.clone(), arriving),
            (format!("{PIN_HOME}{docs}"), json!(saved)),
        ];
        let after = synced(&s, &records, &[arrives]);
        let ours = |t: &&Arc<Tab>| [DOCS, CHANGED].contains(&t.pin_home());
        let ours = after.tabs.values().filter(ours);
        let keys: BTreeSet<&str> = ours.map(|t| t.pin_key()).collect();
        let want = BTreeSet::from(["page", docs.as_str()]);
        assert_eq!(keys, want, "in a folder {in_folder}");
        assert_eq!(
            after.tabs[&docs].pin_key(),
            "page",
            "in a folder {in_folder}"
        );
    }
}

#[test]
fn an_old_key_that_is_removed_leaves_the_pin_in_its_tab_alone() {
    let (s, id) = one_pin_with_another_key();
    let mail = json!({"u": MAIL, "ti": "Mail", "pos": "a0"});
    let old = format!("{PIN_TAB}{id}");
    let records = [(format!("{PIN_TAB}held"), mail), (old.clone(), Value::Null)];
    let after = synced(&s, &records, &[old]);
    assert!(after.tabs[&id].pin.is_some());
    assert_eq!(after.tabs[&id].pin_key(), "held");
}

fn one_folder_with_another_key() -> (BrowserState, GroupId, TabId) {
    let m = mac("pc-held");
    pin_and_folder(&m);
    let mut s = (*m.store.snapshot()).clone();
    let id: GroupId = s.groups.keys().next().unwrap().clone();
    let docs = s.groups[&id].tab_ids[0].clone();
    let groups = Arc::make_mut(&mut s.groups);
    Arc::make_mut(groups.get_mut(&id).unwrap()).pin_key = Some("held".into());
    (s, id, docs)
}

#[test]
fn a_folder_under_an_old_key_reuses_a_folder_only_if_the_one_it_holds_was_removed() {
    for held in [Held::Synced, Held::Removed, Held::NeverSynced] {
        let (s, id, docs) = one_folder_with_another_key();
        let look = |name: &str| json!({"n": name, "pos": "a1"});
        let member =
            |url: &str, group: &str| json!({"u": url, "ti": "Page", "pos": "a0", "g": group});
        let arrives = [format!("{PIN_GROUP}{id}"), format!("{PIN_TAB}arrives")];
        let mut records = held_record(held, PIN_GROUP, look("Work"));
        if held == Held::Synced {
            records.push((format!("{PIN_TAB}{docs}"), member(DOCS, "held")));
        }
        records.push((arrives[0].clone(), look("Team")));
        records.push((arrives[1].clone(), member(NEWS, id.as_str())));
        let after = synced(&s, &records, &arrives);
        let names: BTreeSet<&str> = after.groups.values().map(|g| g.name.as_str()).collect();
        if held == Held::Removed {
            assert_eq!(names, BTreeSet::from(["Team"]), "{held:?}");
        } else {
            assert_eq!(names, BTreeSet::from(["Team", "Work"]), "{held:?}");
            assert_eq!(after.groups[&id].name, "Work", "{held:?}");
        }
    }
}

#[test]
fn a_new_tab_pin_is_the_same_under_each_of_its_addresses_and_a_fragment_still_counts() {
    let cases = [
        ("ardia://newtab", "chrome://newtab/#most-visited", 1),
        ("https://app.example/#one", "https://app.example/#one", 1),
        ("https://app.example/#one", "https://app.example/#two", 2),
    ];
    for (home, address, want) in cases {
        let (mut s, id) = one_pin_with_another_key();
        let tabs = Arc::make_mut(&mut s.tabs);
        Arc::make_mut(tabs.get_mut(&id).unwrap()).pinned_url = Some(home.into());
        let pin = |url: &str| json!({"u": url, "ti": "Page", "pos": "a0"});
        let arrives = format!("{PIN_TAB}{id}");
        let records = [
            (format!("{PIN_TAB}held"), pin(home)),
            (arrives.clone(), pin(address)),
        ];
        let after = synced(&s, &records, &[arrives]);
        let pinned = after.tabs.values().filter(|t| t.pin.is_some());
        assert_eq!(pinned.count(), want, "{home} and {address}");
    }
}

#[test]
fn a_folder_that_moved_into_or_out_of_another_one_was_not_removed() {
    for moved_in in [true, false] {
        let (s, id, docs) = one_folder_with_another_key();
        let page =
            |group: &str, url: &str| json!({"u": url, "ti": "Page", "pos": "a0", "g": group});
        let look = |name: &str| json!({"n": name, "pos": "a1"});
        let arrives = [format!("{PIN_GROUP}{id}"), format!("{PIN_TAB}arrives")];
        let mut records = vec![
            (arrives[0].clone(), look("Team")),
            (arrives[1].clone(), page(id.as_str(), NEWS)),
        ];
        let (top, nested) = (format!("{PIN_GROUP}held"), format!("{PIN_NEST_GROUP}held"));
        if moved_in {
            let inner = json!({"n": "Work", "p": "outer", "pos": "a1"});
            records.push((top, Value::Null));
            records.push((nested, inner));
            records.push((format!("{PIN_GROUP}outer"), look("Outer")));
            records.push((format!("{PIN_TAB}{docs}"), page("outer", DOCS)));
            let member = json!({"g": "held", "pos": "a0"});
            records.push((format!("{PIN_NEST_TAB}{docs}"), member));
        } else {
            records.push((top, look("Work")));
            records.push((nested, Value::Null));
            records.push((format!("{PIN_TAB}{docs}"), page("held", DOCS)));
        }
        let after = synced(&s, &records, &arrives);
        let names: BTreeSet<&str> = after.groups.values().map(|g| g.name.as_str()).collect();
        let both = names.contains("Work") && names.contains("Team");
        assert!(both, "moved in {moved_in}: {names:?}");
        assert_eq!(after.groups[&id].name, "Work", "moved in {moved_in}");
    }
}

#[test]
fn a_folder_under_an_old_key_with_the_same_name_or_a_page_in_common_is_the_same_folder() {
    let cases = [
        ("Work", NEWS, 0),
        ("Team", DOCS, 0),
        ("Team", DOCS, 1),
        ("Team", DOCS, 2),
    ];
    for (name, url, folders) in cases {
        let (s, id, docs) = one_folder_with_another_key();
        let page =
            |group: &str, url: &str| json!({"u": url, "ti": "Page", "pos": "a0", "g": group});
        let nested = |name: &str, parent: &str| json!({"n": name, "p": parent, "pos": "a1"});
        let look = |name: &str| json!({"n": name, "pos": "a1"});
        let (group, nest) = (
            |id: &str| format!("{PIN_GROUP}{id}"),
            |id: &str| format!("{PIN_NEST_GROUP}{id}"),
        );
        let mut records = vec![
            (group("held"), look("Work")),
            (format!("{PIN_TAB}{docs}"), page("held", DOCS)),
        ];
        let outer = if folders == 0 { id.as_str() } else { "outer" };
        records.push((format!("{PIN_TAB}arrives"), page(outer, url)));
        if folders == 0 {
            records.push((group(id.as_str()), look(name)));
        } else {
            let inner = if folders == 1 { id.as_str() } else { "inner" };
            records.push((group("outer"), look("Outer")));
            records.push((nest(id.as_str()), nested(name, "outer")));
            records.push((
                format!("{PIN_NEST_TAB}arrives"),
                json!({"g": inner, "pos": "a0"}),
            ));
        }
        if folders == 2 {
            records.push((nest("inner"), nested("Inner", id.as_str())));
        }
        let changed: Vec<String> = records.iter().skip(2).map(|r| r.0.clone()).collect();
        let after = synced(&s, &records, &changed);
        let named = after
            .groups
            .values()
            .filter(|g| g.name == "Work" || g.name == "Team");
        let found: Vec<&str> = named.map(|g| g.name.as_str()).collect();
        assert_eq!(
            found.len(),
            1,
            "{name}, {url}, {folders} folders around: {found:?}"
        );
    }
}

#[test]
fn a_page_counts_for_the_folder_it_is_shown_in_not_for_one_its_nested_record_leads_to() {
    let (s, id, docs) = one_folder_with_another_key();
    let look = |name: &str| json!({"n": name, "pos": "a1"});
    let page = |group: &str, url: &str| json!({"u": url, "ti": "Page", "pos": "a0", "g": group});
    let records = [
        (format!("{PIN_GROUP}held"), look("Work")),
        (format!("{PIN_TAB}{docs}"), page("held", DOCS)),
        (format!("{PIN_GROUP}first"), look("First")),
        (format!("{PIN_TAB}shown"), page("first", DOCS)),
        (
            format!("{PIN_NEST_TAB}shown"),
            json!({"g": "inner", "pos": "a0"}),
        ),
        (
            format!("{PIN_NEST_GROUP}inner"),
            json!({"n": "Inner", "p": id.as_str(), "pos": "a1"}),
        ),
        (format!("{PIN_GROUP}{id}"), look("Team")),
        (format!("{PIN_TAB}arrives"), page(id.as_str(), NEWS)),
    ];
    let changed: Vec<String> = records.iter().skip(2).map(|r| r.0.clone()).collect();
    let after = synced(&s, &records, &changed);
    let names: BTreeSet<&str> = after.groups.values().map(|g| g.name.as_str()).collect();
    assert!(
        names.contains("Work") && names.contains("Team"),
        "{names:?}"
    );
}

#[test]
fn a_local_file_showing_a_web_page_does_not_claim_the_web_pin_on_join() {
    let m = mac("pc-file-join");
    open_win(&m.store, &default_profile(), Some(OTHER));
    let group = (
        format!("{PIN_GROUP}work"),
        json!({"n": "Work", "pos": "a0"}),
    );
    let page = json!({"u": MAIL, "g": "work", "pos": "a0"});
    let mine = [group.clone(), (format!("{PIN_TAB}local"), page.clone())];
    let mut local = synced(&m.store.snapshot(), &mine, std::slice::from_ref(&mine[1].0));
    let file = "file:///C:/Users/Ann/Taxes.pdf";
    super::tab_mut(&mut local, "local").unwrap().pinned_url = Some(file.into());
    let mut scope = scope_of(&[group, (format!("{PIN_TAB}remote"), page)]);
    scope.await_remote = Some(true);
    scope.joined = false;
    let records = ApplyRecords::new(&scope, 2, 0, false, &|| false);
    let (cx, _engine) = crate::adapters::data_engine::fake::context(local, "AAAA");
    let mut adapter = super::PinnedAdapter {
        cx,
        profile: default_profile(),
    };
    let changes = scope.records.keys().cloned().collect();
    assert!(adapter.apply(&scope.visible("pin"), &changes, &records));
    let state = adapter.cx.host.state();
    let members = &state.groups["work"].tab_ids;
    let pins: BTreeMap<_, _> = members
        .iter()
        .map(|id| &state.tabs[id])
        .map(|tab| (tab.pin_key(), tab.pin_home()))
        .collect();
    assert_eq!(pins, BTreeMap::from([("local", file), ("remote", MAIL)]));
}

#[test]
fn local_file_pins_follow_every_move_of_their_nested_group() {
    const FILE: &str = "file:///private/Taxes.pdf";
    let m = mac("pc-files");
    open_win(&m.store, &default_profile(), Some(OTHER));
    let layout = |root: Option<&str>, keep_outer: bool| {
        let nested = root.filter(|&key| key != "inner");
        let outer = keep_outer.then(|| json!({"n": "Work", "pos": "a0"}));
        let top = (root == Some("inner")).then(|| json!({"n": "Inner", "pos": "a1"}));
        vec![
            (format!("{PIN_GROUP}work"), json!(outer)),
            (
                format!("{PIN_TAB}docs"),
                json!({"u": DOCS, "g": keep_outer.then_some("work"), "pos": "a2"}),
            ),
            (
                format!("{PIN_GROUP}other"),
                json!({"n": "Other", "pos": "a2"}),
            ),
            (format!("{PIN_GROUP}inner"), json!(top)),
            (
                format!("{PIN_NEST_GROUP}inner"),
                json!(nested.map(|p| json!({"n": "Inner", "p": p}))),
            ),
            (
                format!("{PIN_TAB}web"),
                json!({"u": NEWS, "g": root, "pos": "a0"}),
            ),
            (
                format!("{PIN_NEST_TAB}web"),
                json!(nested.map(|_| json!({"g": "inner"}))),
            ),
        ]
    };
    let page = format!("{PIN_TAB}page");
    let inner = format!("{PIN_NEST_TAB}page");
    let home = format!("{PIN_HOME}page");
    let mut before = layout(Some("work"), true);
    let shared = before.len();
    before.push((page.clone(), json!({"u": MAIL, "g": "work", "pos": "a1"})));
    before.push((inner.clone(), json!({"g": "inner"})));
    before.push((home.clone(), json!(MAIL)));
    let changed: Vec<_> = before.iter().map(|(key, _)| key.clone()).collect();
    let mut local = synced(&m.store.snapshot(), &before, &changed);
    let tab = super::tab_mut(&mut local, "page").unwrap();
    tab.url = FILE.into();
    tab.pinned_url = Some(FILE.into());
    let mut direct = local.clone();
    let groups = Arc::make_mut(&mut direct.groups);
    let folder = Arc::make_mut(groups.get_mut("inner").unwrap());
    folder.tab_ids.retain(|id| id.as_str() != "page");
    let after = synced(&direct, &before, &[format!("{PIN_TAB}web")]);
    let id = &after.tabs["page"].id;
    assert!(after.groups["work"].tab_ids.contains(id));
    assert!(!after.groups["inner"].tab_ids.contains(id));
    for (root, keep_outer, expected) in [
        (Some("work"), true, "inner"),
        (Some("other"), true, "inner"),
        (Some("inner"), true, "inner"),
        (None, true, "work"),
        (None, false, ""),
    ] {
        for held in [Held::NeverSynced, Held::Synced, Held::Removed] {
            let mut incoming = layout(root, keep_outer);
            for (key, value) in &before[shared..] {
                match held {
                    Held::NeverSynced => (),
                    Held::Synced => incoming.push((key.clone(), value.clone())),
                    Held::Removed => incoming.push((key.clone(), Value::Null)),
                }
            }
            let mut scope = scope_of(&incoming);
            for (key, value) in &before {
                if scope.records.contains_key(key) && !value.is_null() {
                    scope.base.insert(key.clone(), value.to_string());
                }
            }
            for (joining, rebasing) in [(false, false), (true, false), (false, true), (true, true)]
            {
                let case =
                    format!("{root:?}, {keep_outer}, {held:?}, join {joining}, rebase {rebasing}");
                scope.await_remote = Some(joining);
                scope.joined = !joining;
                let (cx, _engine) =
                    crate::adapters::data_engine::fake::context(local.clone(), "AAAA");
                let profile = default_profile();
                let mut homes = super::small::HomesAdapter::new(&cx, &profile);
                let mut pins = super::PinnedAdapter { cx, profile };
                let mut records = ApplyRecords::new(&scope, 2, 0, !joining, &|| false);
                records.rebasing = rebasing;
                let changes = scope.records.keys().cloned().collect();
                let extract = ExtractContext::new(&scope, 2);
                let mut check_private = |pins: &mut super::PinnedAdapter| {
                    let sent = pins.extract(&extract).unwrap();
                    let saved = homes.extract(&extract).unwrap();
                    for (out, key) in [(&sent, &page), (&sent, &inner), (&saved, &home)] {
                        assert!(!out.values.contains_key(key), "{case}: {key}");
                        assert!(out.ignore.as_ref().unwrap()(key), "{case}: {key}");
                    }
                };
                check_private(&mut pins);
                assert!(
                    pins.apply(&scope.visible("pin"), &changes, &records),
                    "{case}"
                );
                check_private(&mut pins);
                let state = pins.cx.host.state();
                let tab = &state.tabs["page"];
                assert_eq!(tab.pin_home(), FILE, "{case}");
                assert_eq!(tab.pin.is_some(), expected.is_empty(), "{case}");
                if !expected.is_empty() {
                    assert!(state.groups[expected].tab_ids.contains(&tab.id), "{case}");
                }
            }
        }
    }
}

#[test]
fn for_every_small_tree_of_folders_place_name_and_address_are_those_sync_shows() {
    const FOLDERS: [&str; 3] = ["a", "b", "c"];
    const PLACES: [&str; 4] = ["a", "b", "c", "removed"];
    let m = mac("pc-trees");
    open_win(&m.store, &default_profile(), Some(OTHER));
    let s = (*m.store.snapshot()).clone();
    let mut names = 0;
    for n in 0..5_usize.pow(3) * 4 * 5 * 2 {
        let [first, second, third] = [n % 5, n / 5 % 5, n / 25 % 5];
        let (outer, inner) = (PLACES[n / 125 % 4], PLACES.get(n / 500 % 5));
        let has_both_records = n / 2500 == 1;
        let mut records = Vec::new();
        for (name, parent) in FOLDERS.iter().zip([first, second, third]) {
            let parent = PLACES.get(parent);
            if parent.is_none() || has_both_records {
                let top = json!({"n": format!("{name} at the top"), "pos": "a1"});
                records.push((format!("{PIN_GROUP}{name}"), top));
            }
            if parent.is_some() || has_both_records {
                let inside = json!({"n": format!("{name} inside"), "p": parent, "pos": "a1"});
                records.push((format!("{PIN_NEST_GROUP}{name}"), inside));
            }
        }
        let page = json!({"u": DOCS, "ti": "Docs", "pos": "a0", "g": outer});
        records.push((format!("{PIN_TAB}page"), page));
        records.push((format!("{PIN_HOME}page"), json!(CHANGED)));
        if let Some(inner) = inner {
            let member = json!({"g": inner, "pos": "a0"});
            records.push((format!("{PIN_NEST_TAB}page"), member));
        }
        let changed: Vec<String> = records.iter().map(|r| r.0.clone()).collect();
        let after = synced(&s, &records, &changed);
        let holds = |g: &&Arc<TabGroup>| g.tab_ids.iter().any(|t| t.as_str() == "page");
        let mut shown: BTreeSet<&str> = BTreeSet::new();
        for g in after.groups.values().filter(holds) {
            let mut at = Some(g);
            while let Some(g) = at {
                shown.insert(g.pin_key());
                at = g.parent_id.as_ref().and_then(|p| after.groups.get(p));
            }
        }
        let scope = scope_of(&records);
        let held = || false;
        let known = ApplyRecords::new(&scope, 2, 0, true, &held);
        let visible = scope.visible("pin");
        let ids = Ids::new(&visible, &known);
        let counted: BTreeSet<&str> = ids.folders_around("page").into_iter().collect();
        assert_eq!(counted, shown, "{records:?}");
        for g in after.groups.values() {
            assert_eq!(
                ids.name_of(g.pin_key()),
                Some(g.name.as_str()),
                "{records:?}"
            );
            names += 1;
        }
        let home = after.tabs[&TabId::new("page")].pin_home();
        assert_eq!(home, CHANGED, "{records:?}");
        assert_eq!(ids.address_of("page").as_deref(), Some(home), "{records:?}");
    }
    assert!(names > 5000, "{names}");
}

#[test]
fn in_a_chain_of_any_length_a_page_counts_for_the_folders_sync_shows_it_in() {
    let m = mac("pc-deep");
    open_win(&m.store, &default_profile(), Some(OTHER));
    let s = (*m.store.snapshot()).clone();
    let levels = MAX_GROUP_DEPTH + 1;
    for folders in [levels - 1, levels, levels + 1, levels + 7, 2000] {
        let mut records = vec![(
            format!("{PIN_GROUP}level-0"),
            json!({"n": "Level 0", "pos": "a1"}),
        )];
        for n in 1..folders {
            let parent = format!("level-{}", n - 1);
            let folder = json!({"n": format!("Level {n}"), "p": parent, "pos": "a1"});
            records.push((format!("{PIN_NEST_GROUP}level-{n}"), folder));
        }
        let page = json!({"u": DOCS, "ti": "Docs", "pos": "a0", "g": "level-0"});
        records.push((format!("{PIN_TAB}page"), page));
        let member = json!({"g": format!("level-{}", folders - 1), "pos": "a0"});
        records.push((format!("{PIN_NEST_TAB}page"), member));
        let changed: Vec<String> = records.iter().map(|r| r.0.clone()).collect();
        let after = synced(&s, &records, &changed);
        let holds = |g: &&Arc<TabGroup>| g.tab_ids.iter().any(|t| t.as_str() == "page");
        let shown = after.groups.values().filter(holds);
        let shown: BTreeSet<&str> = shown.map(|g| g.pin_key()).collect();
        let scope = scope_of(&records);
        let held = || false;
        let known = ApplyRecords::new(&scope, 2, 0, true, &held);
        let visible = scope.visible("pin");
        let ids = Ids::new(&visible, &known);
        let counted: BTreeSet<&str> = ids.folders_around("page").into_iter().collect();
        assert_eq!(counted, shown, "{folders} folders");
        assert_eq!(counted.len(), folders.min(levels), "{folders} folders");
    }
}

type Records = BTreeMap<String, Value>;

fn landed(s: &BrowserState, before: &Records, now: &Records) -> BrowserState {
    let differs = |(key, value): &(&String, &Value)| before.get(*key) != Some(value);
    let changed: Vec<String> = now.iter().filter(differs).map(|r| r.0.clone()).collect();
    let records: Vec<(String, Value)> = now.clone().into_iter().collect();
    synced(s, &records, &changed)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Unknown,
    Top,
    Nested,
    Removed,
}

fn takes_the_same_one_along(at: [Place; 2], to: [Place; 2]) -> bool {
    to[0] == Place::Unknown && at[1].is_live() && to[1] == Place::Removed
}

impl Place {
    fn is_live(self) -> bool {
        matches!(self, Place::Top | Place::Nested)
    }

    fn next(self) -> &'static [Place] {
        match self {
            Place::Unknown => &[Place::Unknown, Place::Top, Place::Nested, Place::Removed],
            Place::Top | Place::Nested => &[Place::Top, Place::Nested, Place::Removed],
            Place::Removed => &[Place::Removed],
        }
    }
}

struct PinWalk<'a> {
    old: &'a str,
    url: &'a str,
    steps: usize,
}

impl PinWalk<'_> {
    fn go(&mut self, s: &BrowserState, records: &Records, at: [Place; 2], trail: &str) {
        let places = |place: Place| place.next().iter().filter(|p| **p != Place::Nested);
        for held in places(at[0]) {
            for old in places(at[1]) {
                let to = [*held, *old];
                let is_one = self.url == MAIL;
                if to == at || is_one && takes_the_same_one_along(at, to) {
                    continue;
                }
                let mut now = records.clone();
                for (place, key, url) in [(held, "held", MAIL), (old, self.old, self.url)] {
                    let pin = json!({"u": url, "ti": "Page", "pos": "a0"});
                    match place {
                        Place::Unknown => continue,
                        Place::Removed => now.insert(format!("{PIN_TAB}{key}"), Value::Null),
                        _ => now.insert(format!("{PIN_TAB}{key}"), pin),
                    };
                }
                let after = landed(s, records, &now);
                let mut want = BTreeSet::new();
                if *held != Place::Removed {
                    want.insert(format!(" {MAIL}"));
                }
                if old.is_live() {
                    want.insert(format!(" {}", self.url));
                }
                let trail = format!("{trail} -> {to:?}");
                let want: Vec<String> = want.into_iter().collect();
                assert_eq!(pins(&after), want, "{} {trail}", self.url);
                self.steps += 1;
                self.go(&after, &now, to, &trail);
            }
        }
    }
}

#[test]
fn in_every_order_of_arrivals_and_removals_exactly_the_pins_that_are_left_stay() {
    for (url, steps) in [(MAIL, 47), (CHANGED, 51)] {
        let (s, id) = one_pin_with_another_key();
        let mut walk = PinWalk {
            old: id.as_str(),
            url,
            steps: 0,
        };
        walk.go(&s, &Records::new(), [Place::Unknown; 2], "start");
        assert_eq!(walk.steps, steps, "{url}");
    }
}

struct FolderWalk<'a> {
    keys: [&'a str; 2],
    pages: [&'a str; 2],
    name: &'a str,
    url: &'a str,
    steps: usize,
}

impl FolderWalk<'_> {
    fn is_one(&self) -> bool {
        self.name == "Work" || self.url == DOCS
    }

    fn put(&self, now: &mut Records, folder: usize, place: Place) {
        let (key, page) = (self.keys[folder], self.pages[folder]);
        let (name, url) = [("Work", DOCS), (self.name, self.url)][folder];
        let names = [PIN_GROUP, PIN_NEST_GROUP].map(|prefix| format!("{prefix}{key}"));
        let pages = [PIN_TAB, PIN_NEST_TAB].map(|prefix| format!("{prefix}{page}"));
        let was_known = names.iter().any(|name| now.contains_key(name));
        for record in names.iter().chain(&pages) {
            if let Some(value) = now.get_mut(record) {
                *value = Value::Null;
            }
        }
        let shown = |group: &str| json!({"u": url, "ti": "Page", "pos": "a0", "g": group});
        match place {
            Place::Unknown => (),
            Place::Top => {
                now.insert(names[0].clone(), json!({"n": name, "pos": "a1"}));
                now.insert(pages[0].clone(), shown(key));
            }
            Place::Nested => {
                let inner = json!({"n": name, "p": "outer", "pos": "a1"});
                now.insert(names[1].clone(), inner);
                now.insert(pages[0].clone(), shown("outer"));
                now.insert(pages[1].clone(), json!({"g": key, "pos": "a0"}));
            }
            Place::Removed => {
                if !was_known {
                    now.insert(names[0].clone(), Value::Null);
                    now.insert(pages[0].clone(), Value::Null);
                }
            }
        }
    }

    fn check(&self, after: &BrowserState, [held, old]: [Place; 2], trail: &str) {
        let (held, old) = (held != Place::Removed, old.is_live());
        let is_one = self.is_one();
        let of_ours = |g: &&Arc<TabGroup>| g.name == "Work" || g.name == "Team";
        let ours = after.groups.values().filter(of_ours);
        let mut found: Vec<&str> = ours.map(|g| g.name.as_str()).collect();
        found.sort_unstable();
        let case = format!("{} {} {trail}: {found:?}", self.name, self.url);
        let want = usize::from(held) + usize::from(old) - usize::from(held && old && is_one);
        assert_eq!(found.len(), want, "{case}");
        if !is_one {
            assert_eq!(found.contains(&"Work"), held, "{case}");
            assert_eq!(found.contains(&"Team"), old, "{case}");
        }
        let pins = pins(after);
        let homes = pins.iter().map(|p| p.rsplit(' ').next().unwrap());
        let mut homes: BTreeSet<&str> = homes.collect();
        homes.remove(NEWS);
        homes.remove(MAIL);
        let mut left = BTreeSet::new();
        left.extend(held.then_some(DOCS));
        left.extend(old.then_some(self.url));
        assert_eq!(homes, left, "{case}, {pins:?}");
    }

    fn go(
        &mut self,
        s: &BrowserState,
        records: &Records,
        at: [Place; 2],
        trail: &str,
        more: usize,
    ) {
        for held in at[0].next() {
            for old in at[1].next() {
                let to = [*held, *old];
                if to == at {
                    continue;
                }
                let mut now = records.clone();
                self.put(&mut now, 0, *held);
                self.put(&mut now, 1, *old);
                let after = landed(s, records, &now);
                let trail = format!("{trail} -> {to:?}");
                self.check(&after, to, &trail);
                self.steps += 1;
                if more > 1 {
                    self.go(&after, &now, to, &trail, more - 1);
                }
            }
        }
    }
}

#[test]
fn in_every_order_of_arrivals_moves_and_removals_exactly_the_folders_that_are_left_stay() {
    let mut steps = 0;
    for name in ["Work", "Team"] {
        for url in [DOCS, CHANGED] {
            let (s, id, docs) = one_folder_with_another_key();
            let mut walk = FolderWalk {
                keys: ["held", id.as_str()],
                pages: [docs.as_str(), "arrives"],
                name,
                url,
                steps: 0,
            };
            let news = json!({"u": NEWS, "ti": "News", "pos": "a0", "g": "outer"});
            let outer = json!({"n": "Outer", "pos": "a2"});
            let mut start = Records::from([
                (format!("{PIN_GROUP}outer"), outer),
                (format!("{PIN_TAB}news"), news),
            ]);
            walk.put(&mut start, 0, Place::Top);
            let s = landed(&s, &Records::new(), &start);
            walk.go(&s, &start, [Place::Top, Place::Unknown], "start", 3);
            steps += walk.steps;
        }
    }
    assert_eq!(steps, 1036);
}

#[test]
fn a_tab_that_moved_on_after_its_pin_was_removed_keeps_its_page_when_the_pin_comes_back() {
    const SHOWN: [(&str, bool); 6] = [
        ("https://mail.example/", true),
        ("https://mail.example", true),
        ("https://mail.example/#/salary", false),
        ("https://mail.example/salary", false),
        ("https://mail.example/?q=salary", false),
        (CHANGED, false),
    ];
    for case in 0..48 {
        let (shown, is_the_pins_page) = SHOWN[case / 8];
        let [is_loaded, both_had_it, is_the_remover] = [1, 2, 4].map(|bit| case & bit != 0);
        let case = format!(
            "{shown}, loaded {is_loaded}, both had it {both_had_it}, the remover {is_the_remover}"
        );
        let folder = tmp();
        let macs = [mac("pc-a"), mac("pc-b"), mac("pc-c")];
        let [a, b, c] = &macs;
        pin_and_folder(a);
        if both_had_it {
            pin_and_folder(b);
        } else {
            open_win(&b.store, &default_profile(), Some(OTHER));
        }
        open_win(&c.store, &default_profile(), Some(OTHER));
        let path = pstr(folder.path());
        a.engine.turn_on(&path).unwrap();
        a.cycles(2);
        for m in [b, c] {
            m.engine.enter_phrase(&path, &a.words()).unwrap();
            settle(&[m, a]);
        }
        settle(&[a, b, c]);
        let moves_on = if is_the_remover { c } else { b };
        let left = pinned_tab(moves_on, MAIL);
        edit(moves_on, Action::ActivateTab { tab: left.clone() });
        a.engine.stop(false);
        let tab = pinned_tab(c, MAIL);
        edit(c, Action::SetPin { tab, pin: None });
        settle(&[c, b]);
        let update = PageUpdate {
            url: Some(shown.into()),
            ..PageUpdate::default()
        };
        edit(
            moves_on,
            Action::UpdatePage {
                tab: left.clone(),
                update,
            },
        );
        if !is_loaded {
            let window = moves_on.store.snapshot().tabs[&left].window_id.clone();
            open(moves_on, &window, OTHER);
            edit(
                moves_on,
                Action::SleepTabs {
                    tabs: vec![left.clone()],
                },
            );
        }
        let before = moves_on.store.snapshot().tabs[&left].clone();
        assert_eq!(
            (before.url.as_str(), before.pin.is_some()),
            (shown, false),
            "{case}"
        );
        assert_eq!(before.page.is_asleep(), !is_loaded, "{case}");
        while a.engine.edit_clock.lock().last() <= c.engine.edit_clock.lock().last() {
            a.engine.edit_clock.lock().tick();
        }
        let tabs = vec![pinned_tab(a, MAIL)];
        let name = "New".into();
        edit(
            a,
            Action::GroupTabs {
                tabs,
                name,
                pinned: true,
            },
        );
        a.engine.enter_phrase(&path, &c.words()).unwrap();
        settle(&[a, b, c]);
        if !is_the_pins_page {
            moves_on.cycles(3);
            let after = moves_on.store.snapshot().tabs[&left].clone();
            assert_eq!(
                (after.url.as_str(), after.pin.is_some()),
                (shown, false),
                "{case}: its page is gone"
            );
            for m in macs.iter().filter(|m| m.name != moves_on.name) {
                let s = m.store.snapshot();
                assert!(
                    s.tabs.values().all(|t| t.url != shown),
                    "{case}: {} has it",
                    m.name
                );
            }
        }
        assert_eq!(
            pinned_tab(moves_on, MAIL) == left,
            is_the_pins_page,
            "{case}"
        );
        let s = moves_on.store.snapshot();
        let keys: Vec<&str> = s.tabs.values().map(|t| t.pin_key()).collect();
        let different: BTreeSet<&str> = keys.iter().copied().collect();
        assert_eq!(different.len(), keys.len(), "{case}: {keys:?}");
        for m in [a, b, c] {
            let found = pins(&m.store.snapshot());
            assert!(
                found.contains(&format!("New {MAIL}")),
                "{case}, {}: {found:?}",
                m.name
            );
        }
    }
}

fn three_that_share_tabs(both_had_it: bool) -> ([Mac; 3], tempfile::TempDir) {
    let folder = tmp();
    let macs = [mac("pc-a"), mac("pc-b"), mac("pc-c")];
    let [a, b, c] = &macs;
    pin_and_folder(a);
    if both_had_it {
        pin_and_folder(b);
    } else {
        open_win(&b.store, &default_profile(), Some(OTHER));
    }
    open_win(&c.store, &default_profile(), Some(OTHER));
    let path = pstr(folder.path());
    a.engine.turn_on(&path).unwrap();
    a.cycles(2);
    for m in [b, c] {
        m.engine.enter_phrase(&path, &a.words()).unwrap();
        settle(&[m, a]);
    }
    let patch = ProfilePatch {
        sync_tabs: Some(true),
        ..ProfilePatch::default()
    };
    let profile = default_profile();
    edit(a, Action::UpdateProfile { profile, patch });
    settle(&[a, b, c]);
    settle(&[a, b, c]);
    let shares = |m: &Mac| m.store.snapshot().profiles[&default_profile()].sync_tabs;
    assert!(macs.iter().all(shares), "open tabs aren't synced");
    (macs, folder)
}

fn pages_of(m: &Mac) -> Vec<String> {
    let s = m.store.snapshot();
    let members = pinned_group_members(&s.groups);
    let pages = s.tabs.values().filter(|t| t.url != OTHER && t.url != DOCS);
    let pages = pages.map(|t| {
        let is_pin = t.pin.is_some() || members.contains(&t.id);
        format!("{}{}", if is_pin { "pin " } else { "" }, t.url)
    });
    let mut pages: Vec<String> = pages.collect();
    pages.sort();
    pages
}

fn go_on(m: &Mac, tab: &TabId, url: &str, is_loaded: bool) {
    edit(m, Action::ActivateTab { tab: tab.clone() });
    let update = PageUpdate {
        url: Some(url.into()),
        ..PageUpdate::default()
    };
    let tab = tab.clone();
    edit(
        m,
        Action::UpdatePage {
            tab: tab.clone(),
            update,
        },
    );
    if !is_loaded {
        let window = m.store.snapshot().tabs[&tab].window_id.clone();
        open(m, &window, OTHER);
        edit(m, Action::SleepTabs { tabs: vec![tab] });
    }
}

fn unpin_by_hand(m: &Mac) {
    let tab = pinned_tab(m, MAIL);
    if m.store.snapshot().tabs[&tab].pin.is_some() {
        edit(m, Action::SetPin { tab, pin: None });
    } else {
        edit(m, Action::RemoveFromGroups { tabs: vec![tab] });
    }
    let left = pages_of(m);
    assert!(
        !left.contains(&format!("pin {MAIL}")),
        "still a pin: {left:?}"
    );
}

fn put_into(m: &Mac, name: &str) {
    let tabs = vec![pinned_tab(m, MAIL)];
    let (name, pinned) = (name.into(), true);
    edit(m, Action::GroupTabs { tabs, name, pinned });
}

fn remove_it(macs: &[Mac; 3]) -> TabId {
    let [a, b, c] = macs;
    let left = pinned_tab(b, MAIL);
    edit(b, Action::ActivateTab { tab: left.clone() });
    a.engine.stop(false);
    unpin_by_hand(c);
    settle(&[c, b]);
    left
}

fn wait_for_later_time(macs: &[Mac; 3]) {
    let [a, _, c] = macs;
    while a.engine.edit_clock.lock().last() <= c.engine.edit_clock.lock().last() {
        a.engine.edit_clock.lock().tick();
    }
}

#[test]
fn a_tab_that_all_computers_share_keeps_its_page_whenever_a_removed_pin_comes_back() {
    for case in 0..8 {
        let [is_loaded, both_had_it, same_page] = [1, 2, 4].map(|bit| case & bit != 0);
        let case = format!("loaded {is_loaded}, both had it {both_had_it}, same page {same_page}");
        let (macs, folder) = three_that_share_tabs(both_had_it);
        let [a, b, c] = &macs;
        let path = pstr(folder.path());
        let mut want: Vec<String> = Vec::new();
        for (name, page) in [
            ("New", CHANGED),
            ("Newer", if same_page { CHANGED } else { NEWS }),
        ] {
            let before = pages_of(b);
            let left = remove_it(&macs);
            go_on(b, &left, page, is_loaded);
            settle(&[b, c]);
            wait_for_later_time(&macs);
            put_into(a, name);
            a.engine.enter_phrase(&path, &c.words()).unwrap();
            settle(&[a, b, c]);
            settle(&[a, b, c]);
            if want.is_empty() {
                want = before;
            }
            want.push(page.to_owned());
            want.sort();
            for m in &macs {
                assert_eq!(pages_of(m), want, "{case}, {name}: {}", m.name);
            }
        }
    }
}

#[test]
fn a_shared_tab_stays_one_tab_when_the_pin_changes_before_the_last_computer_syncs() {
    for both_had_it in [false, true] {
        let (macs, folder) = three_that_share_tabs(both_had_it);
        let [a, b, c] = &macs;
        let path = pstr(folder.path());
        let left = remove_it(&macs);
        let window = c.store.snapshot().window_order[0].clone();
        open(c, &window, OTHER);
        let tab = c
            .store
            .snapshot()
            .tabs
            .values()
            .find(|t| t.url == MAIL)
            .unwrap()
            .id
            .clone();
        edit(c, Action::SleepTabs { tabs: vec![tab] });
        go_on(b, &left, CHANGED, false);
        settle(&[b, c]);
        wait_for_later_time(&macs);
        put_into(a, "New");
        a.engine.enter_phrase(&path, &b.words()).unwrap();
        settle(&[a, b]);
        put_into(a, "Newer");
        settle(&[a, b]);
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        let found = macs.each_ref().map(pages_of);
        let changed = |pages: &Vec<String>| pages.iter().filter(|page| *page == CHANGED).count();
        assert_eq!(
            found.each_ref().map(changed),
            [1; 3],
            "{both_had_it}: {found:?}"
        );
        assert!(
            found.iter().all(|pages| *pages == found[0]),
            "{both_had_it}: {found:?}"
        );
    }
}

#[test]
fn a_tab_that_all_computers_share_can_be_pinned_on_another_page() {
    const THIRD: &str = "https://third.example/";
    for case in 0..16 {
        let bits = [1, 2, 4, 8].map(|bit| case & bit != 0);
        let [is_loaded, both_had_it, others_sleep, c_moves_on] = bits;
        let case = format!(
            "loaded {is_loaded}, both had it {both_had_it}, others sleep {others_sleep}, c moves on {c_moves_on}"
        );
        let (macs, _folder) = three_that_share_tabs(both_had_it);
        let [a, b, c] = &macs;
        let left = [a, b, c].map(|m| pinned_tab(m, MAIL));
        for (m, tab) in macs.iter().zip(&left) {
            edit(m, Action::ActivateTab { tab: tab.clone() });
        }
        unpin_by_hand(c);
        settle(&[c, b, a]);
        let mut want = pages_of(b);
        assert!(want.iter().all(|page| page == MAIL), "{case}: {want:?}");
        let key = left[0].as_str();
        let left = [a, b, c].map(|m| {
            let s = m.store.snapshot();
            let mut tabs = s.tabs.values().filter(|t| t.pin_key() == key);
            tabs.next().expect("the shared tab").id.clone()
        });
        for (m, tab) in [(a, &left[0]), (c, &left[2])]
            .into_iter()
            .filter(|_| others_sleep)
        {
            let window = m.store.snapshot().tabs[tab].window_id.clone();
            open(m, &window, OTHER);
            edit(
                m,
                Action::SleepTabs {
                    tabs: vec![tab.clone()],
                },
            );
        }
        settle(&[a, b, c]);
        if c_moves_on {
            go_on(c, &left[2], THIRD, !others_sleep);
            want.push(THIRD.to_owned());
        }
        go_on(b, &left[1], CHANGED, is_loaded);
        let tab = left[1].clone();
        let pin = Some(TabPin::Row);
        edit(b, Action::SetPin { tab, pin });
        settle(&[b, a, c]);
        settle(&[b, a, c]);
        if others_sleep {
            want.remove(want.iter().position(|page| page == MAIL).unwrap());
        }
        want.push(format!("pin {CHANGED}"));
        want.sort();
        for m in &macs {
            assert_eq!(pages_of(m), want, "{case}: {}", m.name);
        }
    }
}

#[test]
fn a_tab_shared_by_two_windows_stays_one_tab_in_each_when_its_pin_comes_back() {
    for is_loaded in [false, true] {
        let folder = tmp();
        let macs = [mac("pc-a"), mac("pc-b"), mac("pc-c")];
        let [a, b, c] = &macs;
        pin_and_folder(a);
        let windows = [(); 2].map(|()| open_win(&b.store, &default_profile(), Some(OTHER)));
        open_win(&c.store, &default_profile(), Some(OTHER));
        let settings = Action::UpdateSettings {
            patch: SettingsPatch::new().set("shareTabsAcrossWindows", true),
            from_sync: false,
        };
        edit(b, settings);
        let path = pstr(folder.path());
        a.engine.turn_on(&path).unwrap();
        a.cycles(2);
        for m in [b, c] {
            m.engine.enter_phrase(&path, &a.words()).unwrap();
            settle(&[m, a]);
        }
        settle(&[a, b, c]);
        a.engine.stop(false);
        let tab = pinned_tab(b, MAIL);
        edit(b, Action::ActivateTab { tab });
        let tab = pinned_tab(c, MAIL);
        edit(c, Action::SetPin { tab, pin: None });
        settle(&[c, b]);
        let copies = |url: &str| {
            let s = b.store.snapshot();
            let in_window = |w: &WindowId| -> Vec<TabId> {
                let ids = s.windows[w].tab_ids.iter();
                ids.filter(|id| s.tabs[*id].url == url).cloned().collect()
            };
            windows.each_ref().map(in_window)
        };
        let left = copies(MAIL)
            .into_iter()
            .flatten()
            .next()
            .expect("a tab is left");
        edit(b, Action::ActivateTab { tab: left.clone() });
        let update = PageUpdate {
            url: Some(CHANGED.into()),
            ..PageUpdate::default()
        };
        edit(
            b,
            Action::UpdatePage {
                tab: left.clone(),
                update,
            },
        );
        if !is_loaded {
            let window = b.store.snapshot().tabs[&left].window_id.clone();
            open(b, &window, OTHER);
            edit(b, Action::SleepTabs { tabs: vec![left] });
        }
        let before = copies(CHANGED).map(|ids| ids.len());
        while a.engine.edit_clock.lock().last() <= c.engine.edit_clock.lock().last() {
            a.engine.edit_clock.lock().tick();
        }
        let tabs = vec![pinned_tab(a, MAIL)];
        let name = "New".into();
        let pinned = true;
        edit(a, Action::GroupTabs { tabs, name, pinned });
        a.engine.enter_phrase(&path, &c.words()).unwrap();
        settle(&[a, b, c]);
        b.cycles(3);
        let after = copies(CHANGED).map(|ids| ids.len());
        let s = b.store.snapshot();
        let keys = s
            .tabs
            .values()
            .filter(|t| t.url == CHANGED)
            .map(|t| t.pin_key().to_owned());
        let keys: BTreeSet<String> = keys.collect();
        assert_eq!(
            keys.len(),
            1,
            "loaded {is_loaded}: the windows are parted: {keys:?}"
        );
        assert_eq!(
            before,
            [1, 1],
            "loaded {is_loaded}: the windows don't share the tab"
        );
        assert_eq!(after, before, "loaded {is_loaded}");
    }
}

#[test]
fn a_shared_tab_that_never_was_a_pin_stays_one_tab_when_it_is_pinned_on_another_page() {
    for case in 0..4 {
        let [others_sleep, restarts] = [1, 2].map(|bit| case & bit != 0);
        let (macs, _folder) = three_that_share_tabs(false);
        let [a, b, c] = &macs;
        let window = b.store.snapshot().window_order[0].clone();
        let tab = open(b, &window, NEWS);
        settle(&[b, a, c]);
        for m in [a, c] {
            let s = m.store.snapshot();
            let copy = s
                .tabs
                .values()
                .find(|t| t.url == NEWS)
                .expect("it is shared");
            let (tab, window) = (copy.id.clone(), copy.window_id.clone());
            edit(m, Action::ActivateTab { tab: tab.clone() });
            if others_sleep {
                open(m, &window, OTHER);
                edit(m, Action::SleepTabs { tabs: vec![tab] });
            }
        }
        settle(&[a, b, c]);
        if restarts {
            macs.iter().for_each(forget_what_is_in_memory);
            settle(&[a, b, c]);
        }
        go_on(b, &tab, CHANGED, true);
        let pin = Some(TabPin::Row);
        edit(b, Action::SetPin { tab, pin });
        settle(&[b, a, c]);
        settle(&[b, a, c]);
        for m in &macs {
            let pages = pages_of(m);
            assert_eq!(
                pages.len(),
                2,
                "others sleep {others_sleep}, {}: {pages:?}",
                m.name
            );
            let is_pin = pages.contains(&format!("pin {CHANGED}"));
            assert!(is_pin || !others_sleep, "{}: {pages:?}", m.name);
        }
    }
}

fn forget_what_is_in_memory(m: &Mac) {
    *m.engine.memory.lock() = crate::adapters::AdapterMemory::default();
}

#[test]
fn a_shared_tab_left_over_from_a_pin_keeps_its_page_after_a_restart() {
    for is_loaded in [false, true] {
        let (macs, folder) = three_that_share_tabs(false);
        let [a, b, c] = &macs;
        let left = remove_it(&macs);
        go_on(b, &left, CHANGED, is_loaded);
        settle(&[b, c]);
        macs.iter().for_each(forget_what_is_in_memory);
        settle(&[b, c]);
        wait_for_later_time(&macs);
        put_into(a, "New");
        let path = pstr(folder.path());
        a.engine.enter_phrase(&path, &c.words()).unwrap();
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        for m in &macs {
            let want = [CHANGED.to_owned(), format!("pin {MAIL}")];
            assert_eq!(pages_of(m), want, "loaded {is_loaded}: {}", m.name);
        }
    }
}

#[test]
fn two_shared_tabs_left_over_from_one_pin_stay_two_when_the_first_one_moved_on() {
    for is_loaded in [false, true] {
        let (macs, folder) = three_that_share_tabs(false);
        let [a, b, c] = &macs;
        let path = pstr(folder.path());
        for (name, first_goes_on) in [("New", true), ("Newer", false)] {
            let left = remove_it(&macs);
            go_on(b, &left, CHANGED, is_loaded);
            settle(&[b, c]);
            wait_for_later_time(&macs);
            put_into(a, name);
            a.engine.enter_phrase(&path, &c.words()).unwrap();
            settle(&[a, b, c]);
            if first_goes_on {
                for m in &macs {
                    let s = m.store.snapshot();
                    let first = s.tabs.values().find(|t| t.url == CHANGED).unwrap();
                    let (first, window) = (first.id.clone(), first.window_id.clone());
                    open(m, &window, OTHER);
                    edit(m, Action::SleepTabs { tabs: vec![first] });
                }
                let s = b.store.snapshot();
                let first = s.tabs.values().find(|t| t.url == CHANGED).unwrap();
                go_on(b, &first.id, NEWS, is_loaded);
                settle(&[b, a, c]);
            }
            settle(&[a, b, c]);
        }
        for m in &macs {
            let want = [CHANGED.to_owned(), NEWS.to_owned(), format!("pin {MAIL}")];
            assert_eq!(pages_of(m), want, "loaded {is_loaded}: {}", m.name);
        }
    }
}

fn mail_tabs(m: &Mac) -> Vec<TabId> {
    let s = m.store.snapshot();
    let is_mail = |t: &&Arc<Tab>| t.url == MAIL || t.pin_home() == MAIL;
    let found = s.tabs.values().filter(is_mail);
    found.map(|t| t.id.clone()).collect()
}

fn three_with_a_folder(b_had_it: bool, b_shares_windows: bool) -> ([Mac; 3], tempfile::TempDir) {
    let folder = tmp();
    let macs = [mac("pc-a"), mac("pc-b"), mac("pc-c")];
    let [a, b, c] = &macs;
    pin_and_folder(a);
    if b_had_it {
        pin_and_folder(b);
    } else {
        open_win(&b.store, &default_profile(), Some(OTHER));
    }
    if b_shares_windows {
        open_win(&b.store, &default_profile(), Some(OTHER));
        let patch = SettingsPatch::new().set("shareTabsAcrossWindows", true);
        let from_sync = false;
        edit(b, Action::UpdateSettings { patch, from_sync });
    }
    open_win(&c.store, &default_profile(), Some(OTHER));
    let path = pstr(folder.path());
    a.engine.turn_on(&path).unwrap();
    a.cycles(2);
    for m in [b, c] {
        m.engine.enter_phrase(&path, &a.words()).unwrap();
        settle(&[m, a]);
    }
    settle(&[a, b, c]);
    (macs, folder)
}

fn is_in_folder(m: &Mac, name: &str) -> bool {
    let s = m.store.snapshot();
    let holds_it = |ids: &[TabId]| ids.iter().any(|id| s.tabs[id].pin_home() == MAIL);
    let mut folders = s.groups.values().filter(|g| g.pinned && g.name == name);
    folders.any(|g| holds_it(&g.tab_ids))
}

#[test]
fn a_removed_pin_that_comes_back_takes_the_tab_that_is_still_open() {
    for case in 0..8 {
        let [turns_sync_off, both_had_it, is_loaded] = [1, 2, 4].map(|bit| case & bit != 0);
        let case = format!("sync off {turns_sync_off}, both {both_had_it}, loaded {is_loaded}");
        let (macs, folder) = three_with_a_folder(both_had_it, false);
        let [a, b, c] = &macs;
        let path = pstr(folder.path());
        for goes_to in ["the folder New", "no folder"] {
            let on_b = pinned_tab(b, MAIL);
            edit(b, Action::ActivateTab { tab: on_b.clone() });
            if turns_sync_off {
                a.engine.stop(false);
            }
            unpin_by_hand(c);
            settle(&[c, b]);
            let left = b.store.snapshot().tabs[&on_b].clone();
            assert!(left.pin.is_none(), "{case}, {goes_to}");
            if !is_loaded {
                open(b, &left.window_id, OTHER);
                edit(
                    b,
                    Action::SleepTabs {
                        tabs: vec![on_b.clone()],
                    },
                );
            }
            wait_for_later_time(&macs);
            if goes_to == "no folder" {
                let tab = pinned_tab(a, MAIL);
                let tabs = vec![tab.clone()];
                edit(a, Action::RemoveFromGroups { tabs });
                let pin = Some(TabPin::Row);
                edit(a, Action::SetPin { tab, pin });
            } else {
                put_into(a, "New");
            }
            if turns_sync_off {
                a.engine.enter_phrase(&path, &b.words()).unwrap();
            }
            settle(&[a, b, c]);
            settle(&[a, b, c]);
            assert_eq!(
                mail_tabs(b),
                std::slice::from_ref(&on_b),
                "{case}, {goes_to}"
            );
            assert_eq!(pinned_tab(b, MAIL), on_b, "{case}, {goes_to}");
            for m in [a, b, c] {
                assert_eq!(mail_tabs(m).len(), 1, "{case}, {goes_to}: {}", m.name);
                assert!(
                    is_in_folder(m, "New") == (goes_to != "no folder"),
                    "{case}, {goes_to}: {}",
                    m.name
                );
            }
        }
    }
}

#[test]
fn a_returning_pin_leaves_a_tab_alone_that_is_a_pin_a_shared_tab_or_on_another_page_by_then() {
    for by_then in ["a pin", "a shared tab", "on another page"] {
        let (macs, folder) = three_with_a_folder(true, false);
        let [a, b, c] = &macs;
        let on_b = remove_it(&macs);
        let tab = on_b.clone();
        match by_then {
            "a pin" => {
                let pin = Some(TabPin::Row);
                edit(b, Action::SetPin { tab, pin });
            }
            "a shared tab" => {
                let patch = ProfilePatch {
                    sync_tabs: Some(true),
                    ..ProfilePatch::default()
                };
                let profile = default_profile();
                edit(b, Action::UpdateProfile { profile, patch });
            }
            _ => go_on(b, &on_b, CHANGED, true),
        }
        settle(&[b, c]);
        let before = b.store.snapshot().tabs[&on_b].clone();
        wait_for_later_time(&macs);
        put_into(a, "New");
        let path = pstr(folder.path());
        a.engine.enter_phrase(&path, &c.words()).unwrap();
        settle(&[a, b, c]);
        let after = b.store.snapshot().tabs[&on_b].clone();
        assert_eq!(after.url, before.url, "{by_then}");
        assert_eq!(after.pin, before.pin, "{by_then}");
        assert_eq!(after.pin_key(), before.pin_key(), "{by_then}");
        assert!(is_in_folder(b, "New"), "{by_then}");
    }
}

fn mail_by_window(m: &Mac) -> Vec<Vec<(String, bool)>> {
    let s = m.store.snapshot();
    let members = pinned_group_members(&s.groups);
    let in_window = |w: &Arc<state::windows::BrowserWindow>| {
        let here = w.tab_ids.iter().map(|id| &s.tabs[id]);
        let here = here.filter(|t| t.url == MAIL || t.pin_home() == MAIL);
        let is_pin = |t: &Tab| t.pin.is_some() || members.contains(&t.id);
        here.map(|t| (t.pin_key().to_owned(), is_pin(t))).collect()
    };
    s.windows.values().map(in_window).collect()
}

fn come_back_with_two_windows(b_had_it: bool, shared: bool) -> [Vec<Vec<(String, bool)>>; 2] {
    let (macs, folder) = three_with_a_folder(b_had_it, shared);
    let [a, b, c] = &macs;
    if !shared {
        open_win(&b.store, &default_profile(), Some(OTHER));
        b.cycles(2);
    }
    remove_it(&macs);
    let before = mail_by_window(b);
    wait_for_later_time(&macs);
    put_into(a, "New");
    let path = pstr(folder.path());
    a.engine.enter_phrase(&path, &c.words()).unwrap();
    settle(&[a, b, c]);
    b.cycles(3);
    assert!(is_in_folder(b, "New"), "{b_had_it}, {shared}");
    [before, mail_by_window(b)]
}

#[test]
fn a_returning_pin_is_there_once_in_each_of_two_windows() {
    for b_had_it in [false, true] {
        let [before, after] = come_back_with_two_windows(b_had_it, false);
        let left: usize = before.iter().map(Vec::len).sum();
        assert_eq!(left, 1, "{b_had_it}: {before:?}");
        for window in &after {
            assert!(matches!(window[..], [(_, true)]), "{b_had_it}: {after:?}");
        }
    }
}

#[test]
fn a_returning_pin_takes_shared_window_copies_with_its_key_and_leaves_others_linked() {
    for b_had_it in [false, true] {
        let [before, after] = come_back_with_two_windows(b_had_it, true);
        let open = |windows: &[Vec<(String, bool)>]| -> Vec<Vec<String>> {
            let open = |tabs: &Vec<(String, bool)>| {
                let open = tabs.iter().filter(|(_, is_pin)| !is_pin);
                open.map(|(key, _)| key.clone()).collect()
            };
            windows.iter().map(open).collect()
        };
        assert!(
            before.iter().all(|w| w.len() == 1),
            "{b_had_it}: {before:?}"
        );
        if b_had_it {
            assert_eq!(open(&after), open(&before));
        } else {
            let is_the_pin = |w: &Vec<(String, bool)>| matches!(w[..], [(_, true)]);
            assert!(after.iter().all(is_the_pin), "{after:?}");
        }
    }
}

#[test]
fn a_noted_tab_gets_the_key_only_if_its_pin_is_back_and_nothing_else_has_it() {
    for case in [
        "back",
        "still removed",
        "back already",
        "shared",
        "on another page",
    ] {
        let m = mac("pc-noted");
        let window = open_win(&m.store, &default_profile(), Some(OTHER));
        let page = if case == "on another page" {
            CHANGED
        } else {
            MAIL
        };
        let tab = open(&m, &window, page);
        if case == "shared" {
            let patch = ProfilePatch {
                sync_tabs: Some(true),
                ..ProfilePatch::default()
            };
            let profile = default_profile();
            edit(&m, Action::UpdateProfile { profile, patch });
        }
        if case == "back already" {
            let tab = open(&m, &window, MAIL);
            let pin = Some(TabPin::Row);
            edit(&m, Action::SetPin { tab, pin });
        }
        let mut s = (*m.store.snapshot()).clone();
        for t in Arc::make_mut(&mut s.tabs).values_mut() {
            if t.pin.is_some() {
                Arc::make_mut(t).pin_key = Some("was".into());
            }
        }
        let pin = |url: &str| json!({"u": url, "ti": "Page", "pos": "a0"});
        let was = match case {
            "still removed" => Value::Null,
            _ => pin(MAIL),
        };
        let [was_key, new_key] = ["was", "new"].map(|key| format!("{PIN_TAB}{key}"));
        let records = [(was_key.clone(), was), (new_key.clone(), pin(NEWS))];
        let left = super::removed_pins::left_over_from(tab.as_str(), "was");
        let after = synced_with(&s, &records, &[was_key, new_key], &left);
        let took_it = after.tabs[&tab].pin_key() == "was";
        assert_eq!(took_it, case == "back", "{case}");
        assert_eq!(after.tabs[&tab].pin.is_some(), took_it, "{case}");
        let pins = after.tabs.values().filter(|t| t.pin.is_some());
        let mails = pins.filter(|t| t.pin_home() == MAIL).count();
        assert_eq!(mails, usize::from(case != "still removed"), "{case}");
    }
}

#[test]
fn the_note_about_a_removed_pin_goes_when_its_tab_is_closed() {
    let (macs, _folder) = three_with_a_folder(true, false);
    let [_, b, c] = &macs;
    let left = remove_it(&macs);
    let noted = || super::removed_pins::noted_pins(&mut b.engine.memory.lock());
    assert_eq!(noted(), 1);
    let tabs = vec![left];
    let last_closes_window = false;
    edit(
        b,
        Action::CloseTabs {
            tabs,
            last_closes_window,
        },
    );
    let tab = pinned_tab(c, DOCS);
    let title = Some("Papers".into());
    edit(c, Action::RenameTab { tab, title });
    settle(&[c, b]);
    assert_eq!(noted(), 0);
}

fn windows_with(m: &Mac, home: &str) -> WindowId {
    let s = m.store.snapshot();
    let mut tabs = s.tabs.values().filter(|t| t.pin_home() == home);
    tabs.next().expect(home).window_id.clone()
}

fn second_window(m: &Mac) -> [WindowId; 2] {
    let s = m.store.snapshot();
    let front = super::home_window(&s, &default_profile()).expect("a window");
    let mut others = s.windows.keys().filter(|w| **w != front);
    let other = others.next().expect("a second window").clone();
    [front, other]
}

fn pin_in(m: &Mac, window: &WindowId) -> TabId {
    let s = m.store.snapshot();
    let mut here = s.windows[window].tab_ids.iter();
    let pin = here.find(|id| s.tabs[*id].pin_home() == MAIL);
    pin.expect("the pin in this window").clone()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum GoesTo {
    NoFolder,
    ANewFolder,
    AFolderItsPageLeaves,
    TheTopApps,
}

fn come_back(macs: &[Mac; 3], path: &str, turned_off: bool, goes_to: GoesTo) {
    let [a, b, c] = macs;
    wait_for_later_time(macs);
    let tab = pinned_tab(a, MAIL);
    let tabs = vec![tab.clone()];
    let pin_loose = |tab: TabId| {
        let tabs = vec![tab.clone()];
        edit(a, Action::RemoveFromGroups { tabs });
        let pin = Some(TabPin::Row);
        edit(a, Action::SetPin { tab, pin });
    };
    if goes_to == GoesTo::TheTopApps {
        let pin = Some(TabPin::TILE);
        edit(
            a,
            Action::SetPin {
                tab: tab.clone(),
                pin,
            },
        );
    } else if goes_to == GoesTo::AFolderItsPageLeaves {
        let page = pinned_tab(a, DOCS);
        let group = a
            .store
            .snapshot()
            .group_of(page.as_str())
            .expect(DOCS)
            .id
            .clone();
        edit(a, Action::DropIntoGroup { group, tabs });
        pin_loose(page);
    } else {
        put_into(a, "New");
    }
    if goes_to == GoesTo::NoFolder {
        pin_loose(tab);
    }
    if turned_off {
        a.engine.enter_phrase(path, &c.words()).unwrap();
    }
    settle(&[a, b, c]);
    settle(&[a, b, c]);
}

fn assert_the_pin_is_there_once(macs: &[Mac; 3], case: &str) {
    for m in macs {
        for window in mail_by_window(m) {
            let is_once = matches!(window[..], [(_, true)]);
            assert!(is_once, "{case}: {} {:?}", m.name, mail_by_window(m));
        }
    }
}

#[test]
fn a_pin_that_comes_back_keeps_the_tab_that_is_open_in_the_second_window() {
    for case in 0..64 {
        let bits = [1, 2, 4, 8].map(|bit| case & bit != 0);
        let [turned_off, b_had_it, is_loaded, more_changes] = bits;
        let places = [
            GoesTo::NoFolder,
            GoesTo::ANewFolder,
            GoesTo::AFolderItsPageLeaves,
            GoesTo::TheTopApps,
        ];
        let goes_to = places[case / 16];
        if goes_to == GoesTo::TheTopApps && !turned_off {
            continue;
        }
        let (macs, folder) = three_with_a_folder(b_had_it, false);
        let [a, b, c] = &macs;
        open_win(&b.store, &default_profile(), Some(OTHER));
        b.cycles(2);
        let [front, other] = second_window(b);
        let left = pin_in(b, &other);
        edit(b, Action::ActivateTab { tab: left.clone() });
        let window = front.clone();
        edit(b, Action::FocusWindow { window });
        if turned_off {
            a.engine.stop(false);
        }
        unpin_by_hand(c);
        settle(&[c, b]);
        if !is_loaded {
            open(b, &other, OTHER);
            let tabs = vec![left.clone()];
            edit(b, Action::SleepTabs { tabs });
        }
        let window = front.clone();
        edit(b, Action::FocusWindow { window });
        settle(&[b, c]);
        let case = format!(
            "turned off {turned_off}, b had it {b_had_it}, loaded {is_loaded}, more changes {more_changes}, {goes_to:?}"
        );
        let open_there = mails_in(b, &other).len() + mails_in(b, &front).len();
        assert_eq!(open_there, 1, "{case}");
        if more_changes {
            let window = windows_with(a, MAIL);
            let tab = open(a, &window, NEWS);
            let pin = Some(TabPin::Row);
            edit(a, Action::SetPin { tab, pin });
        }
        come_back(&macs, &pstr(folder.path()), turned_off, goes_to);
        assert_the_pin_is_there_once(&macs, &case);
        assert_eq!(pin_in(b, &other), left, "{case}");
        for m in &macs {
            let s = m.store.snapshot();
            let mails = s.tabs.values().filter(|t| t.pin_home() == MAIL);
            let is_top_app = |t: &Arc<Tab>| t.pin.as_ref().is_some_and(TabPin::is_tile);
            let count = mails.clone().filter(|t| is_top_app(t)).count();
            let want = if goes_to == GoesTo::TheTopApps {
                mails.count()
            } else {
                0
            };
            assert_eq!(count, want, "{case}: {}", m.name);
        }
        for m in &macs {
            let folders = ["New", "Work"].map(|name| is_in_folder(m, name));
            let want = [GoesTo::ANewFolder, GoesTo::AFolderItsPageLeaves].map(|x| x == goes_to);
            assert_eq!(folders, want, "{case}: {}", m.name);
        }
    }
}

fn mails_in(m: &Mac, window: &WindowId) -> Vec<TabId> {
    let s = m.store.snapshot();
    let members = pinned_group_members(&s.groups);
    let is_open = |id: &&TabId| {
        let t = &s.tabs[*id];
        t.url == MAIL && t.pin.is_none() && !members.contains(&t.id)
    };
    let here = s.windows[window].tab_ids.iter().filter(is_open);
    here.cloned().collect()
}

#[test]
fn a_tab_that_was_pinned_again_by_hand_is_no_longer_the_old_pin() {
    let (macs, folder) = three_with_a_folder(true, false);
    let [a, b, c] = &macs;
    let on_b = remove_it(&macs);
    let own = b.store.snapshot().tabs[&on_b].pin_key().to_owned();
    let noted = || super::removed_pins::noted_pins(&mut b.engine.memory.lock());
    assert_eq!(noted(), 1);
    let tab = on_b.clone();
    let pin = Some(TabPin::Row);
    edit(b, Action::SetPin { tab, pin });
    settle(&[b, c]);
    unpin_by_hand(c);
    settle(&[c, b]);
    let left = b.store.snapshot().tabs[&on_b].clone();
    assert!(left.pin.is_none());
    assert_eq!(noted(), 0);
    wait_for_later_time(&macs);
    put_into(a, "New");
    let path = pstr(folder.path());
    a.engine.enter_phrase(&path, &c.words()).unwrap();
    settle(&[a, b, c]);
    let left = b.store.snapshot().tabs[&on_b].clone();
    assert_eq!((left.pin_key(), left.pin.is_some()), (own.as_str(), false));
    assert!(is_in_folder(b, "New"));
}

#[test]
fn a_noted_tab_that_is_a_pin_again_keeps_its_own_key() {
    let m = mac("pc-pinned-again");
    let window = open_win(&m.store, &default_profile(), Some(OTHER));
    let tab = open(&m, &window, MAIL);
    let left = super::removed_pins::left_over_from(tab.as_str(), "was");
    let pin = Some(TabPin::Row);
    let id = tab.clone();
    edit(&m, Action::SetPin { tab, pin });
    let arrives = [id.as_str(), "was"].map(|key| format!("{PIN_TAB}{key}"));
    let page = json!({"u": MAIL, "ti": "Mail", "pos": "a0"});
    let records = arrives.clone().map(|key| (key, page.clone()));
    let after = synced_with(&m.store.snapshot(), &records, &arrives, &left);
    assert_eq!(after.tabs[&id].pin_key(), id.as_str());
    assert!(after.tabs[&id].pin.is_some());
}

#[test]
fn a_pin_that_arrives_changes_no_key_of_an_ordinary_tab_in_another_window() {
    let m = mac("pc-ordinary");
    let first = open_win(&m.store, &default_profile(), Some(OTHER));
    let tabs = [MAIL, DOCS].map(|url| open(&m, &first, url));
    open_win(&m.store, &default_profile(), Some(OTHER));
    let s = m.store.snapshot();
    assert_ne!(super::home_window(&s, &default_profile()), Some(first));
    let new = format!("{PIN_TAB}new");
    let removed = format!("{PIN_TAB}{}", tabs[0]);
    let page = json!({"u": NEWS, "ti": "News", "pos": "a0"});
    let records = [(new.clone(), page), (removed.clone(), Value::Null)];
    let after = synced(&s, &records, &[new, removed]);
    for tab in &tabs {
        assert_eq!(after.tabs[tab].pin_key(), tab.as_str());
    }
    assert!(after.tabs.values().any(|t| t.pin_home() == NEWS));
}

fn settled(s: BrowserState, before: &BrowserState) -> BrowserState {
    let launch = uuid::Uuid::new_v4().simple().to_string();
    s.settled_after(before, 0, &state::ids::IdGen::with_launch(launch))
}

#[test]
fn a_returning_pin_gets_a_tab_in_front_and_the_open_one_takes_its_copys_place() {
    for case in 0..64 {
        let bits = [1, 2, 4, 8].map(|bit| case & bit != 0);
        let [has_its_id, is_other_profiles, in_a_group, more_changes] = bits;
        let place = ["row", "top app", "folder", "missing folder"][case / 16];
        let is_row = matches!(place, "row" | "missing folder");
        let case = format!(
            "{place}, its id {has_its_id}, other profile's window {is_other_profiles}, group {in_a_group}, more changes {more_changes}"
        );
        let m = mac("pc-front");
        let profile = default_profile();
        let behind = open_win(&m.store, &profile, Some(OTHER));
        let tab = open(&m, &behind, MAIL);
        if in_a_group {
            let tabs = vec![tab.clone()];
            let (name, pinned) = ("Trip".into(), false);
            edit(&m, Action::GroupTabs { tabs, name, pinned });
        }
        let home = open_win(&m.store, &profile, Some(OTHER));
        let mut s = (*m.store.snapshot()).clone();
        if is_other_profiles {
            let other = crate::rebase_tests::create_profile(&m.store, "Other");
            edit(
                &m,
                Action::FocusWindow {
                    window: behind.clone(),
                },
            );
            s = (*m.store.snapshot()).clone();
            let shown = TabId::new("tab-of-other");
            let mut page = (*s.tabs[&tab]).clone();
            page.id = shown.clone();
            page.profile_id = other.clone();
            page.url = OTHER.into();
            page.pin_key = None;
            Arc::make_mut(&mut s.tabs).insert(shown.clone(), Arc::new(page));
            let window = Arc::make_mut(&mut s.windows).get_mut(&behind).unwrap();
            let window = Arc::make_mut(window);
            window.tab_ids.push(shown.clone());
            window.active_tab_ids.insert(other.clone(), shown);
            window.profile_id = other;
        }
        let owner = s.windows[&behind].profile_id.clone();
        let open_tab = Arc::make_mut(&mut s.tabs).get_mut(&tab).unwrap();
        Arc::make_mut(open_tab).pinned_url = Some("https://stale.example/".into());
        assert_eq!(
            super::home_window(&s, &profile),
            Some(home.clone()),
            "{case}"
        );
        let key = if has_its_id { tab.as_str() } else { "was" };
        let left = super::removed_pins::left_over_from(tab.as_str(), "was");
        let mut page = json!({"u": MAIL, "ti": "Mail", "pos": "a0", "t": "Post", "i": "star"});
        let mut records = Vec::new();
        if place == "missing folder" {
            page["g"] = json!("gone");
        }
        if place == "folder" {
            page["g"] = json!("folder");
            let look = json!({"n": "New", "i": null, "c": null, "pos": "a0"});
            records.push((format!("{PIN_GROUP}folder"), look));
        }
        records.push((format!("{PIN_TAB}{key}"), page));
        if more_changes {
            let page = json!({"u": NEWS, "ti": "News", "pos": "a1"});
            records.push((format!("{PIN_TAB}news"), page));
        }
        let changed: Vec<String> = records.iter().map(|(key, _)| key.clone()).collect();
        if is_row {
            records.push((format!("{}{key}", super::PIN_ROW), json!(super::ROW)));
        }
        let (applied, open) = applied_with(&s, &records, &changed, &left);
        let want = super::open_copies::OpenTab {
            key: key.to_owned(),
            id: tab.clone(),
            url: MAIL.into(),
        };
        assert_eq!(open, [want], "{case}");
        let first = settled(applied, &s);
        let next = super::open_copies::take_places_of_copies(&first, &profile, &open);
        let next = next.expect(&case);
        let addresses = next.tabs.values().filter(|t| t.pin_key() == key);
        let addresses: BTreeSet<_> = addresses.map(|t| t.pinned_url.clone()).collect();
        assert_eq!(addresses.len(), 1, "{case}: {addresses:?}");
        let after = settled(next, &first);
        let pin_of = |window: &WindowId| -> Vec<Arc<Tab>> {
            let here = after.windows[window].tab_ids.iter();
            let here = here.map(|id| after.tabs[id].clone());
            here.filter(|t| t.url == MAIL || t.pin_home() == MAIL)
                .collect()
        };
        let [in_front, copy] = [&home, &behind].map(|window| {
            let found = pin_of(window);
            assert_eq!(found.len(), 1, "{case}: {found:?}");
            found[0].clone()
        });
        assert_eq!(copy.id, tab, "{case}");
        assert_eq!(after.windows[&behind].profile_id, owner, "{case}");
        for pin in [&in_front, &copy] {
            let group = after.group_of(pin.id.as_str());
            assert_eq!(pin.pin_key(), key, "{case}");
            assert_eq!(
                group.is_some_and(|g| g.pinned && g.name == "New"),
                place == "folder",
                "{case}"
            );
            assert_eq!(
                pin.pin.as_ref().is_some_and(TabPin::is_tile),
                place == "top app",
                "{case}"
            );
            assert_eq!(pin.pin == Some(TabPin::Row), is_row, "{case}");
            assert!(group.is_none_or(|g| g.pinned), "{case}: still in its group");
            assert_eq!(pin.custom_title.as_deref(), Some("Post"), "{case}");
            assert_eq!(pin.custom_icon.as_deref(), Some("star"), "{case}");
        }
        assert_eq!(copy.pinned_url, in_front.pinned_url, "{case}");
        for window in [&home, &behind] {
            let here = after.windows[window].tab_ids.iter();
            let news = here.filter(|id| after.tabs[*id].pin_home() == NEWS).count();
            assert_eq!(news, usize::from(more_changes), "{case}");
        }
    }
}

#[test]
fn a_tab_in_the_group_its_folder_became_stays_there_until_the_folder_is_back() {
    for is_listed in [false, true] {
        let m = mac("pc-group");
        let behind = open_win(&m.store, &default_profile(), Some(OTHER));
        let tab = open(&m, &behind, MAIL);
        let tabs = vec![tab.clone()];
        let (name, pinned) = ("Trip".into(), false);
        edit(&m, Action::GroupTabs { tabs, name, pinned });
        let front = open_win(&m.store, &default_profile(), Some(OTHER));
        let s = m.store.snapshot();
        let group = s.group_of(tab.as_str()).expect("Trip").pin_key().to_owned();
        let look = json!({"n": "Trip", "i": null, "c": null, "pos": "a0"});
        let page = json!({"u": MAIL, "ti": "Mail", "pos": "a0", "g": group});
        let mut records = vec![(format!("{PIN_TAB}{tab}"), page)];
        records.extend(is_listed.then(|| (format!("{PIN_GROUP}{group}"), look)));
        let changed: Vec<String> = records.iter().map(|(key, _)| key.clone()).collect();
        let after = synced(&s, &records, &changed);
        let is_in_trip = after.group_of(tab.as_str()).is_some_and(|g| !g.pinned);
        assert!(is_in_trip);
        assert_eq!(after.tabs[&tab].pin_key() == tab.as_str(), !is_listed);
        let in_front = after.windows[&front]
            .tab_ids
            .iter()
            .map(|id| &after.tabs[id]);
        let mails = in_front.filter(|t| t.pin_home() == MAIL).count();
        assert_eq!(mails, usize::from(is_listed));
    }
}

#[test]
fn a_returning_pin_takes_no_tab_in_a_split_so_ending_the_split_never_removes_it() {
    for case in 0..48 {
        let bits = [1, 2, 4, 8].map(|bit| case & bit != 0);
        let [b_had_it, is_right, is_behind, into_folder] = bits;
        let end = ["close the tab", "close the other half", "undo the split"][case / 16];
        let case = format!(
            "b had it {b_had_it}, right {is_right}, behind {is_behind}, folder {into_folder}, {end}"
        );
        let (macs, folder) = three_with_a_folder(b_had_it, false);
        let [a, b, c] = &macs;
        if is_behind {
            open_win(&b.store, &default_profile(), Some(OTHER));
            b.cycles(2);
        }
        let home = |m: &Mac| super::home_window(&m.store.snapshot(), &default_profile()).unwrap();
        let front = home(b);
        let window = if is_behind {
            second_window(b)[1].clone()
        } else {
            front.clone()
        };
        let left = pin_in(b, &window);
        edit(b, Action::ActivateTab { tab: left.clone() });
        a.engine.stop(false);
        unpin_by_hand(c);
        settle(&[c, b]);
        let beside = open(b, &window, NEWS);
        let mut tabs = vec![left.clone(), beside.clone()];
        if is_right {
            tabs.reverse();
        }
        let orientation = state::model::Orientation::Horizontal;
        edit(b, Action::SplitTabs { tabs, orientation });
        edit(b, Action::ActivateTab { tab: left.clone() });
        edit(b, Action::FocusWindow { window: front });
        settle(&[b, c]);
        let split = || {
            let s = b.store.snapshot();
            s.split_of(left.as_str()).map(|split| split.id.clone())
        };
        assert!(split().is_some(), "{case}: no split");
        let goes_to = if into_folder {
            GoesTo::ANewFolder
        } else {
            GoesTo::NoFolder
        };
        come_back(&macs, &pstr(folder.path()), true, goes_to);
        let pins_are_there = |when: &str| {
            for m in &macs {
                for window in mail_by_window(m) {
                    let pins = window.iter().filter(|(_, is_pin)| *is_pin).count();
                    assert_eq!(pins, 1, "{case}, {when}: {} {window:?}", m.name);
                }
            }
        };
        pins_are_there("back");
        let s = b.store.snapshot();
        let is_member = pinned_group_members(&s.groups).contains(&left);
        assert!(s.tabs[&left].pin.is_none() && !is_member, "{case}");
        let split = split().expect("the split stays");
        let close = |tab: &TabId| {
            let tabs = vec![tab.clone()];
            let last_closes_window = false;
            edit(
                b,
                Action::CloseTabs {
                    tabs,
                    last_closes_window,
                },
            );
        };
        match end {
            "close the tab" => close(&left),
            "close the other half" => close(&beside),
            _ => edit(b, Action::Unsplit { split }),
        }
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        pins_are_there("after the split");
    }
}

fn show(m: &Mac, tab: &TabId, url: &str, title: &str) {
    edit(m, Action::ActivateTab { tab: tab.clone() });
    let update = PageUpdate {
        url: Some(url.into()),
        title: Some(title.into()),
        ..PageUpdate::default()
    };
    let tab = tab.clone();
    edit(m, Action::UpdatePage { tab, update });
}

fn restart(m: &mut Mac) {
    let mut s = (*m.store.snapshot()).clone();
    for tab in Arc::make_mut(&mut s.tabs).values_mut() {
        Arc::make_mut(tab).page = Default::default();
    }
    s.refresh_frozen_count();
    crate::rebase_tests::relaunch(m, s, "again");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PinPlace {
    Folder,
    Loose,
    TopApp,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Moves,
    Renames,
    GivesAnIcon,
}

const PLACES: [PinPlace; 3] = [PinPlace::Folder, PinPlace::Loose, PinPlace::TopApp];
const CHANGES: [Change; 3] = [Change::Moves, Change::Renames, Change::GivesAnIcon];

fn three_with_a_pin(place: PinPlace, b_shares_windows: bool) -> ([Mac; 3], tempfile::TempDir) {
    let (macs, folder) = three_with_a_folder(false, b_shares_windows);
    let [a, b, c] = &macs;
    let tab = pinned_tab(a, MAIL);
    match place {
        PinPlace::Folder => {
            let docs = pinned_tab(a, DOCS);
            let s = a.store.snapshot();
            let group = s.group_of(docs.as_str()).expect(DOCS).id.clone();
            let tabs = vec![tab.clone()];
            edit(a, Action::DropIntoGroup { group, tabs });
        }
        PinPlace::Loose => {}
        PinPlace::TopApp => {
            let (tab, pin) = (tab.clone(), Some(TabPin::TILE));
            edit(a, Action::SetPin { tab, pin });
        }
    }
    show(a, &tab, MAIL, "Mail");
    settle(&[a, b, c]);
    show(b, &pinned_tab(b, MAIL), MAIL, "Mail");
    settle(&[a, b, c]);
    settle(&[a, b, c]);
    (macs, folder)
}

fn make(m: &Mac, change: Change) {
    let tab = pinned_tab(m, MAIL);
    match change {
        Change::Moves => {
            if m.store.snapshot().tabs[&tab].pin.is_some() {
                let pin = Some(TabPin::Row);
                edit(m, Action::SetPin { tab, pin });
            }
            put_into(m, "Moved");
        }
        Change::Renames => {
            let title = Some("Post".into());
            edit(m, Action::RenameTab { tab, title });
        }
        Change::GivesAnIcon => {
            let icon = Some("star".into());
            edit(m, Action::SetTabIcon { tab, icon });
        }
    }
}

fn has(m: &Mac, change: Change) -> bool {
    let s = m.store.snapshot();
    let tab = &s.tabs[&pinned_tab(m, MAIL)];
    match change {
        Change::Moves => s
            .group_of(tab.id.as_str())
            .is_some_and(|g| g.name == "Moved"),
        Change::Renames => tab.custom_title.as_deref() == Some("Post"),
        Change::GivesAnIcon => tab.custom_icon.as_deref() == Some("star"),
    }
}

fn page_told(m: &Mac) -> (String, String) {
    page_told_for(m, MAIL)
}

fn page_told_for(m: &Mac, home: &str) -> (String, String) {
    let key = format!("{PIN_TAB}{}", {
        let s = m.store.snapshot();
        s.tabs[&pinned_tab(m, home)].pin_key().to_owned()
    });
    let inner = m.engine.inner.lock();
    let mut scopes = inner.scopes.values();
    let record = scopes
        .find_map(|scope| scope.records.get(&key))
        .expect("a record");
    let text = |field: &str| record.v[field].as_str().unwrap_or_default().to_owned();
    (text("u"), text("ti"))
}

#[test]
fn a_change_that_has_arrived_survives_somebody_going_on_in_the_pin() {
    let mut undone = Vec::new();
    for way in 0..36 {
        let (place, change) = (PLACES[way % 3], CHANGES[way / 3 % 3]);
        let [restarts, shares_windows] = [9, 18].map(|bit| way / bit % 2 == 1);
        let case = format!("{place:?} {change:?} restarts {restarts} shares {shares_windows}");
        let (mut macs, _folder) = three_with_a_pin(place, shares_windows);
        if restarts {
            let [a, b, c] = &macs;
            show(a, &pinned_tab(a, MAIL), CHANGED, "Changed");
            settle(&[a, b, c]);
            restart(&mut macs[1]);
        }
        let [a, b, c] = &macs;
        make(a, change);
        a.cycles(1);
        if !restarts {
            show(b, &pinned_tab(b, MAIL), NEWS, "News");
        }
        b.cycles(1);
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        if !macs.iter().all(|m| has(m, change)) {
            undone.push(case);
        } else if !restarts {
            let told = page_told(c);
            let is_page = place == PinPlace::Folder || change == Change::Moves;
            let want = if is_page { NEWS } else { MAIL };
            assert_eq!(told, (want.to_owned(), "News".to_owned()), "{case}");
        }
    }
    assert!(undone.is_empty(), "undone: {undone:#?}");
}

#[test]
fn a_change_to_a_pin_that_came_back_is_not_undone_by_a_tab_that_was_left_over() {
    let mut undone = Vec::new();
    for way in 0..24 {
        let [turned_off, restarts, by_c] = [1, 2, 4].map(|bit| way & bit != 0);
        let change = CHANGES[way / 8];
        let case = format!("off {turned_off} restarts {restarts} {change:?} by c {by_c}");
        let (mut macs, folder) = three_with_a_pin(PinPlace::Loose, false);
        let [a, b, c] = &macs;
        show(c, &pinned_tab(c, MAIL), MAIL, "Mail");
        settle(&[c, a, b]);
        if turned_off {
            a.engine.stop(false);
        }
        show(a, &pinned_tab(a, MAIL), CHANGED, "Changed");
        unpin_by_hand(c);
        settle(&[c, b]);
        wait_for_later_time(&macs);
        put_into(a, "New");
        if turned_off {
            a.engine
                .enter_phrase(&pstr(folder.path()), &c.words())
                .unwrap();
        }
        if restarts {
            restart(&mut macs[1]);
            restart(&mut macs[2]);
        }
        let [a, b, c] = &macs;
        for m in [a, a, c, b, a] {
            m.cycles(1);
        }
        let [first, second] = if by_c { [c, b] } else { [a, c] };
        make(first, change);
        first.cycles(1);
        second.cycles(1);
        settle(&[b, a, c]);
        settle(&[a, b, c]);
        if !macs.iter().all(|m| has(m, change)) {
            undone.push(case);
        }
    }
    assert!(undone.is_empty(), "undone: {undone:#?}");
}

#[test]
fn a_page_somebody_goes_on_to_goes_out_in_the_same_sync() {
    for is_moved in [false, true] {
        let (macs, _folder) = three_with_a_pin(PinPlace::Folder, false);
        let [a, b, c] = &macs;
        show(a, &pinned_tab(a, MAIL), NEWS, "News");
        if is_moved {
            make(a, Change::Moves);
        }
        a.cycles(1);
        c.cycles(1);
        assert_eq!(page_told(c), (NEWS.to_owned(), "News".to_owned()));
        assert_eq!(has(c, Change::Moves), is_moved);
        settle(&[a, b, c]);
        assert_eq!(page_told(b).0, NEWS);
    }
}

#[test]
fn a_page_in_a_pin_that_fell_asleep_is_not_replaced_by_somebody_elses_change() {
    let (macs, _folder) = three_with_a_pin(PinPlace::Folder, false);
    let [a, b, c] = &macs;
    make(a, Change::Renames);
    a.cycles(1);
    let tab = pinned_tab(b, MAIL);
    show(b, &tab, NEWS, "News");
    let window = b.store.snapshot().tabs[&tab].window_id.clone();
    open(b, &window, OTHER);
    edit(b, Action::SleepTabs { tabs: vec![tab] });
    b.cycles(1);
    settle(&[a, b, c]);
    for m in &macs {
        assert_eq!(page_told(m).0, NEWS, "{}", m.name);
    }
}

#[test]
fn a_new_own_address_survives_browsing_on_another_computer() {
    for place in [PinPlace::Loose, PinPlace::TopApp] {
        for browsed_first in [false, true] {
            let (macs, _folder) = three_with_a_pin(place, false);
            let [a, b, c] = &macs;
            let on_b = pinned_tab(b, MAIL);
            if browsed_first {
                show(b, &on_b, NEWS, "News");
            }
            let (tab, url) = (pinned_tab(a, MAIL), Some(CHANGED.into()));
            edit(a, Action::SetPinnedUrl { tab, url });
            a.cycles(1);
            if !browsed_first {
                show(b, &on_b, NEWS, "News");
            }
            b.cycles(1);
            settle(&[a, b, c]);
            let case = format!("{place:?} browsed first {browsed_first}");
            let want = [format!(" {CHANGED}"), format!("Work {DOCS}")];
            for m in &macs {
                assert_eq!(pins(&m.store.snapshot()), want, "{case} on {}", m.name);
            }
            assert_eq!(b.store.snapshot().tabs[&on_b].url, NEWS, "{case}");
        }
    }
}

#[test]
fn two_new_pages_in_a_folder_are_shared_without_waiting() {
    let (macs, _folder) = three_with_a_pin(PinPlace::Folder, false);
    let [a, b, c] = &macs;
    show(a, &pinned_tab(a, MAIL), CHANGED, "Changed");
    a.cycles(1);
    show(b, &pinned_tab(b, MAIL), NEWS, "News");
    b.cycles(1);
    c.cycles(1);
    assert_eq!(page_told(c), (NEWS.to_owned(), "News".to_owned()));
}

#[test]
fn a_new_own_address_is_not_lost_when_somebody_else_renames_the_pin() {
    for place in [PinPlace::Loose, PinPlace::TopApp] {
        let (macs, _folder) = three_with_a_pin(place, false);
        let [a, b, c] = &macs;
        make(a, Change::Renames);
        a.cycles(1);
        let (tab, url) = (pinned_tab(b, MAIL), Some(NEWS.into()));
        edit(b, Action::SetPinnedUrl { tab, url });
        b.cycles(1);
        settle(&[a, b, c]);
        for m in &macs {
            pinned_tab(m, NEWS);
        }
    }
}

fn sleep_during_the_next_write(m: &Mac, tab: &TabId) {
    let (tab, mut is_done) = (tab.clone(), false);
    *m.engine.host.before_install.lock() = Some(Box::new(move |store: &state::BrowserStore| {
        if !std::mem::replace(&mut is_done, true) {
            let tabs = vec![tab.clone()];
            store.dispatch(Action::SleepTabs { tabs }).unwrap();
        }
    }));
}

#[test]
fn a_page_that_waits_is_kept_if_its_tab_falls_asleep_during_the_same_sync() {
    let mut lost = Vec::new();
    for place in PLACES {
        let (macs, _folder) = three_with_a_pin(place, false);
        let [a, b, c] = &macs;
        make(a, Change::Renames);
        a.cycles(1);
        let tab = pinned_tab(b, MAIL);
        show(b, &tab, NEWS, "News");
        let window = b.store.snapshot().tabs[&tab].window_id.clone();
        open(b, &window, OTHER);
        sleep_during_the_next_write(b, &tab);
        assert!(!b.store.snapshot().tabs[&tab].page.is_asleep());
        b.cycles(1);
        *b.engine.host.before_install.lock() = None;
        let s = b.store.snapshot();
        assert!(s.tabs[&tab].page.is_asleep(), "{place:?}: it fell asleep");
        if s.tabs[&tab].url != NEWS {
            lost.push(place);
        }
        assert!(has(b, Change::Renames), "{place:?}: the name has arrived");
        b.cycles(1);
        c.cycles(1);
        assert_eq!(
            page_told(c).1,
            "News",
            "{place:?}: it goes out with the next sync"
        );
        settle(&[b, a, c]);
        settle(&[a, b, c]);
        for m in &macs {
            assert!(has(m, Change::Renames), "{place:?}: {}", m.name);
            assert_eq!(page_told(m).1, "News", "{place:?}: {}", m.name);
        }
    }
    assert!(lost.is_empty(), "lost: {lost:?}");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tabs {
    Shown,
    Behind,
    FallsAsleep,
    NotLoadedYet,
}

#[test]
fn a_pin_removed_elsewhere_stays_removed_and_the_page_somebody_went_on_to_stays_open() {
    let states = [
        Tabs::Shown,
        Tabs::Behind,
        Tabs::FallsAsleep,
        Tabs::NotLoadedYet,
    ];
    let mut wrong = Vec::new();
    for case in 0..12 {
        let (place, state) = (PLACES[case % 3], states[case / 3]);
        let case = format!("{place:?}, {state:?}");
        let (mut macs, _folder) = three_with_a_pin(place, false);
        let tab = pinned_tab(&macs[1], MAIL);
        unpin_by_hand(&macs[0]);
        macs[0].cycles(1);
        show(&macs[1], &tab, NEWS, "News");
        if state != Tabs::Shown {
            let window = macs[1].store.snapshot().tabs[&tab].window_id.clone();
            open(&macs[1], &window, OTHER);
        }
        if state == Tabs::NotLoadedYet {
            restart(&mut macs[1]);
            assert_ne!(page_told(&macs[1]).1, "News", "{case}: not sent yet");
        }
        let [a, b, c] = &macs;
        if state == Tabs::FallsAsleep {
            sleep_during_the_next_write(b, &tab);
        }
        b.cycles(1);
        *b.engine.host.before_install.lock() = None;
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        for m in &macs {
            let s = m.store.snapshot();
            let members = pinned_group_members(&s.groups);
            let mut pins = s
                .tabs
                .values()
                .filter(|t| t.pin.is_some() || members.contains(&t.id));
            if !pins.all(|t| t.pin_home() == DOCS) {
                wrong.push(format!("{case}: the pin is back on {}", m.name));
            }
        }
        let s = b.store.snapshot();
        let page = s.tabs.get(&tab).map(|t| t.url.as_str());
        if page != Some(NEWS) {
            wrong.push(format!("{case}: the page is gone, {page:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn go_on_behind(m: &Mac, is_asleep: bool) -> TabId {
    let [front, back] = second_window(m);
    let tab = pin_in(m, &back);
    show(m, &tab, NEWS, "News");
    open(m, &back, OTHER);
    if is_asleep {
        let tabs = vec![tab.clone()];
        edit(m, Action::SleepTabs { tabs });
    }
    edit(m, Action::FocusWindow { window: front });
    tab
}

#[test]
fn a_page_in_a_back_window_stays_open_when_its_pin_is_removed_elsewhere() {
    let mut wrong = Vec::new();
    for case in 0..12 {
        let place = PLACES[case % 3];
        let [is_asleep, both_went_on] = [3, 6].map(|bit| case / bit % 2 == 1);
        let case = format!("{place:?}, asleep {is_asleep}, both went on {both_went_on}");
        let (mut macs, _folder) = three_with_a_pin(place, false);
        open_win(&macs[1].store, &default_profile(), Some(OTHER));
        {
            let [a, b, c] = &macs;
            settle(&[b, a, c]);
            unpin_by_hand(a);
            a.cycles(1);
        }
        let behind = go_on_behind(&macs[1], is_asleep || both_went_on);
        if both_went_on {
            let [front, _] = second_window(&macs[1]);
            let tab = pin_in(&macs[1], &front);
            show(&macs[1], &tab, CHANGED, "Changed");
            let s = macs[1].store.snapshot();
            let pages = [&tab, &behind].map(|id| s.tabs[id].url.as_str());
            assert_eq!(pages, [CHANGED, NEWS], "{case}: two pages");
        }
        if !is_asleep {
            restart(&mut macs[1]);
        }
        let [a, b, c] = &macs;
        assert!(!b.store.snapshot().tabs[&behind].page.has_page(), "{case}");
        b.cycles(1);
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        for m in &macs {
            let s = m.store.snapshot();
            let members = pinned_group_members(&s.groups);
            let mut pins = s
                .tabs
                .values()
                .filter(|t| t.pin.is_some() || members.contains(&t.id));
            if !pins.all(|t| t.pin_home() == DOCS) {
                wrong.push(format!("{case}: the pin is back on {}", m.name));
            }
        }
        let s = b.store.snapshot();
        let page = s.tabs.get(&behind).map(|t| t.url.as_str());
        if page != Some(NEWS) {
            wrong.push(format!("{case}: the page is gone, {page:?}"));
        }
        if both_went_on && !s.tabs.values().any(|t| t.url == CHANGED) {
            wrong.push(format!("{case}: the front page is gone"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_pin_removed_by_hand_still_closes_its_unloaded_tab_in_the_back_window() {
    for place in PLACES {
        let (macs, _folder) = three_with_a_pin(place, false);
        let b = &macs[1];
        open_win(&b.store, &default_profile(), Some(OTHER));
        let behind = go_on_behind(b, true);
        let [front, _] = second_window(b);
        let tab = pin_in(b, &front);
        if b.store.snapshot().tabs[&tab].pin.is_some() {
            edit(b, Action::SetPin { tab, pin: None });
        } else {
            let tabs = vec![tab];
            edit(b, Action::RemoveFromGroups { tabs });
        }
        let s = b.store.snapshot();
        assert!(!s.tabs.contains_key(&behind), "{place:?}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SecondWindow {
    Behind,
    InFrontAsThePageArrives,
    OpenedAfterwards,
}

#[test]
fn an_untouched_copy_in_a_back_window_closes_with_its_pin() {
    use SecondWindow::*;
    let mut wrong = Vec::new();
    for case in 0..18 {
        let place = PLACES[case % 3];
        let second = [Behind, InFrontAsThePageArrives, OpenedAfterwards][case / 3 % 3];
        let restarts = case >= 9;
        let case = format!("{place:?}, second window {second:?}, restarts {restarts}");
        let (mut macs, _folder) = three_with_a_pin(place, false);
        let first = super::home_window(&macs[1].store.snapshot(), &default_profile()).unwrap();
        {
            let [a, b, c] = &macs;
            let focus_first = || {
                edit(
                    b,
                    Action::FocusWindow {
                        window: first.clone(),
                    },
                )
            };
            if second != OpenedAfterwards {
                open_win(&b.store, &default_profile(), Some(OTHER));
                settle(&[b, a, c]);
            }
            if second == Behind {
                focus_first();
            }
            show(a, &pinned_tab(a, MAIL), NEWS, "News");
            settle(&[a, b, c]);
            if second == OpenedAfterwards {
                open_win(&b.store, &default_profile(), Some(OTHER));
                settle(&[b, a, c]);
            }
            focus_first();
        }
        if restarts {
            restart(&mut macs[1]);
        }
        let [a, b, c] = &macs;
        let [front, back] = second_window(b);
        assert_eq!(front, first, "{case}");
        let behind = pin_in(b, &back);
        assert!(!b.store.snapshot().tabs[&behind].page.has_page(), "{case}");
        unpin_by_hand(a);
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        if b.store.snapshot().tabs.contains_key(&behind) {
            wrong.push(case);
        }
    }
    assert!(wrong.is_empty(), "still open: {wrong:#?}");
}

#[test]
fn a_pin_that_fell_asleep_with_a_waiting_page_does_not_undo_the_next_change() {
    for place in PLACES {
        let (macs, _folder) = three_with_a_pin(place, false);
        let [a, b, c] = &macs;
        make(a, Change::Renames);
        a.cycles(1);
        let tab = pinned_tab(b, MAIL);
        show(b, &tab, NEWS, "News");
        let window = b.store.snapshot().tabs[&tab].window_id.clone();
        open(b, &window, OTHER);
        b.cycles(1);
        edit(b, Action::SleepTabs { tabs: vec![tab] });
        make(a, Change::GivesAnIcon);
        a.cycles(1);
        b.cycles(1);
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        for m in &macs {
            assert!(has(m, Change::Renames), "{place:?}: {}", m.name);
            assert!(has(m, Change::GivesAnIcon), "{place:?}: {}", m.name);
            assert_eq!(page_told(m).1, "News", "{place:?}: {}", m.name);
        }
    }
}

#[test]
fn a_page_that_waits_goes_on_waiting_at_every_look_of_the_same_sync() {
    for sleeps_before in 1..3 {
        let m = mac("pc-looks");
        let window = open_win(&m.store, &default_profile(), Some(OTHER));
        let tab = open(&m, &window, MAIL);
        let tabs = vec![tab.clone()];
        let (name, pinned) = ("Work".into(), true);
        edit(&m, Action::GroupTabs { tabs, name, pinned });
        show(&m, &tab, MAIL, "Mail");
        open(&m, &window, OTHER);
        let state = (*m.store.snapshot()).clone();
        let (cx, _engine) = crate::adapters::data_engine::fake::context(state, "AAAA");
        let store = cx.host.store().clone();
        let profile = default_profile();
        let mut adapter = super::PinnedAdapter { cx, profile };
        let mut look = |scope: &ScopeState| {
            let found = adapter.extract(&ExtractContext::new(scope, 0));
            found.expect("the profile's pins").values
        };
        let told: Vec<(String, Value)> = look(&ScopeState::default()).into_iter().collect();
        let mut scope = scope_of(&told);
        for (key, value) in &told {
            scope.base.insert(key.clone(), value.to_string());
        }
        let update = PageUpdate {
            url: Some(NEWS.into()),
            title: Some("News".into()),
            ..PageUpdate::default()
        };
        let page = Action::UpdatePage {
            tab: tab.clone(),
            update,
        };
        store.dispatch(page).unwrap();
        let key = format!("{PIN_TAB}{tab}");
        for n in 0..3 {
            if n == sleeps_before {
                let tabs = vec![tab.clone()];
                store.dispatch(Action::SleepTabs { tabs }).unwrap();
                assert!(store.snapshot().tabs[&tab].page.is_asleep());
            }
            let seen = look(&scope);
            assert_eq!(
                seen[&key]["u"], MAIL,
                "look {n}, asleep from {sleeps_before}"
            );
        }
    }
}

#[test]
fn an_opened_copy_at_the_pins_own_address_closes_with_its_pin() {
    for place in PLACES {
        let (macs, _folder) = three_with_a_pin(place, false);
        let [a, b, c] = &macs;
        open_win(&b.store, &default_profile(), Some(OTHER));
        settle(&[b, a, c]);
        let [front, back] = second_window(b);
        let behind = pin_in(b, &back);
        show(b, &behind, MAIL, "Mail");
        open(b, &back, OTHER);
        let tabs = vec![behind.clone()];
        edit(b, Action::SleepTabs { tabs });
        edit(b, Action::FocusWindow { window: front });
        settle(&[b, a, c]);
        let s = b.store.snapshot();
        let tab = &s.tabs[&behind];
        assert_eq!(
            (tab.window_id.clone(), tab.url.as_str()),
            (back, MAIL),
            "{place:?}"
        );
        assert!(tab.last_active_at > tab.created_at, "{place:?}: opened");
        unpin_by_hand(a);
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        assert!(!b.store.snapshot().tabs.contains_key(&behind), "{place:?}");
    }
}

fn fall_asleep_on(m: &Mac, url: &str, title: &str) -> TabId {
    let tab = pinned_tab(m, MAIL);
    show(m, &tab, url, title);
    let window = m.store.snapshot().tabs[&tab].window_id.clone();
    open(m, &window, OTHER);
    let tabs = vec![tab.clone()];
    edit(m, Action::SleepTabs { tabs });
    tab
}

#[test]
fn a_sleeping_pin_keeps_its_page_when_somebody_changes_a_pin() {
    let changes = [None, Some(Change::Renames), Some(Change::GivesAnIcon)];
    let cases = PLACES.into_iter().flat_map(|p| changes.map(|c| (p, c)));
    let mut lost = Vec::new();
    for (place, change) in cases {
        let (mut macs, _folder) = three_with_a_pin(place, false);
        let [a, b, c] = &macs;
        let tab = fall_asleep_on(b, NEWS, "News");
        settle(&[b, a, c]);
        settle(&[a, b, c]);
        match change {
            Some(change) => make(a, change),
            None => change_docs(a),
        }
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        assert!(change.is_none_or(|change| has(b, change)), "{place:?}");
        restart(&mut macs[1]);
        let s = macs[1].store.snapshot();
        if s.tabs[&tab].url != NEWS {
            lost.push(format!("{place:?} {change:?}: {}", s.tabs[&tab].url));
        }
    }
    assert!(lost.is_empty(), "lost: {lost:#?}");
}

#[test]
fn a_sleeping_pin_takes_a_new_address_or_page() {
    for place in PLACES {
        let (macs, _folder) = three_with_a_pin(place, false);
        let [a, b, c] = &macs;
        let tab = fall_asleep_on(b, NEWS, "News");
        settle(&[b, a, c]);
        settle(&[a, b, c]);
        let on_a = pinned_tab(a, MAIL);
        if place == PinPlace::Folder {
            show(a, &on_a, CHANGED, "Changed");
        } else {
            let url = Some(CHANGED.into());
            edit(a, Action::SetPinnedUrl { tab: on_a, url });
        }
        settle(&[a, b, c]);
        assert_eq!(b.store.snapshot().tabs[&tab].url, CHANGED, "{place:?}");
    }
}

#[test]
fn a_sleeping_pin_that_is_moved_into_a_folder_takes_the_page_shared_there() {
    for place in [PinPlace::Loose, PinPlace::TopApp] {
        for restarts in [false, true] {
            let case = format!("{place:?}, restarts {restarts}");
            let (mut macs, _folder) = three_with_a_pin(place, false);
            let [a, b, c] = &macs;
            let tab = fall_asleep_on(b, NEWS, "News");
            settle(&[b, a, c]);
            show(a, &pinned_tab(a, MAIL), CHANGED, "Changed");
            settle(&[a, b, c]);
            assert_eq!(b.store.snapshot().tabs[&tab].url, NEWS, "{case}");
            make(a, Change::Moves);
            a.cycles(1);
            b.cycles(1);
            if restarts {
                let saved = (*b.store.snapshot()).clone();
                crate::rebase_tests::relaunch(&mut macs[1], saved, "again");
            }
            let [a, b, c] = &macs;
            settle(&[b, a, c]);
            settle(&[b, a, c]);
            assert!(has(b, Change::Moves), "{case}");
            for m in &macs {
                assert_eq!(page_told(m).0, CHANGED, "{case}: {}", m.name);
            }
            let on_c = pinned_tab(c, MAIL);
            assert_eq!(c.store.snapshot().tabs[&on_c].url, CHANGED, "{case}");
        }
    }
}

#[test]
fn a_sleeping_pin_that_is_moved_out_of_its_folder_is_back_at_its_own_address() {
    let (macs, _folder) = three_with_a_pin(PinPlace::Folder, false);
    let [a, b, c] = &macs;
    let tab = fall_asleep_on(b, NEWS, "News");
    settle(&[b, a, c]);
    assert_eq!(page_told(c).0, NEWS);
    let tabs = vec![pinned_tab(a, MAIL)];
    edit(a, Action::DropPinnedRows { tabs, before: None });
    settle(&[a, b, c]);
    settle(&[b, a, c]);
    assert!(b.store.snapshot().tabs[&tab].pin.is_some());
    for m in [b, c] {
        let on_m = pinned_tab(m, MAIL);
        assert_eq!(m.store.snapshot().tabs[&on_m].url, MAIL, "{}", m.name);
        assert_eq!(page_told(m), (MAIL.into(), "Mail".into()), "{}", m.name);
    }
}

#[test]
fn a_waiting_page_of_a_sleeping_pin_undoes_nothing_after_a_restart() {
    for place in PLACES {
        let (mut macs, _folder) = three_with_a_pin(place, false);
        make(&macs[0], Change::Renames);
        macs[0].cycles(1);
        let b = &macs[1];
        let tab = pinned_tab(b, MAIL);
        show(b, &tab, NEWS, "News");
        let window = b.store.snapshot().tabs[&tab].window_id.clone();
        open(b, &window, OTHER);
        b.cycles(1);
        let tabs = vec![tab.clone()];
        edit(b, Action::SleepTabs { tabs });
        let saved = (*b.store.snapshot()).clone();
        crate::rebase_tests::relaunch(&mut macs[1], saved, "again");
        let [a, b, c] = &macs;
        assert!(b.store.snapshot().tabs[&tab].page.is_asleep());
        make(a, Change::GivesAnIcon);
        a.cycles(1);
        b.cycles(1);
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        for m in &macs {
            assert!(has(m, Change::Renames), "{place:?}: {}", m.name);
            assert!(has(m, Change::GivesAnIcon), "{place:?}: {}", m.name);
            assert_eq!(page_told(m).1, "News", "{place:?}: {}", m.name);
        }
        assert_eq!(b.store.snapshot().tabs[&tab].url, NEWS, "{place:?}");
    }
}

fn own_addresses(macs: &[Mac; 3]) -> [Vec<String>; 3] {
    macs.each_ref().map(|m| {
        let s = m.store.snapshot();
        let members = pinned_group_members(&s.groups);
        let pins = s.tabs.values().filter(|t| members.contains(&t.id));
        let homes = pins.map(|t| t.pin_home().to_owned());
        homes.filter(|home| home != DOCS).collect()
    })
}

fn sync_in_order(macs: &[Mac; 3], order: &str) {
    for who in order.bytes() {
        macs[usize::from(who - b'a')].cycles(1);
    }
}

fn come_back_on_another_page(is_moved: bool) -> ([Mac; 3], tempfile::TempDir, TabId) {
    let (macs, folder) = three_with_a_folder(false, false);
    let [a, b, c] = &macs;
    let group = {
        let s = a.store.snapshot();
        let docs = pinned_tab(a, DOCS);
        s.group_of(docs.as_str()).expect(DOCS).id.clone()
    };
    let tab = pinned_tab(a, MAIL);
    let tabs = vec![tab.clone()];
    edit(
        a,
        Action::DropIntoGroup {
            group,
            tabs: tabs.clone(),
        },
    );
    settle(&[a, b, c]);
    assert_eq!(own_addresses(&macs), [[MAIL]; 3]);
    unpin_by_hand(c);
    settle(&[c, b]);
    wait_for_later_time(&macs);
    go_on(a, &tab, CHANGED, true);
    if is_moved {
        let (name, pinned) = ("New".into(), true);
        edit(a, Action::GroupTabs { tabs, name, pinned });
    }
    (macs, folder, tab)
}

#[test]
fn a_pin_that_comes_back_on_another_page_brings_its_own_address_with_it() {
    let orders = ["abc", "abb", "acc", "abcbc", "acbbc", "abcabc"];
    let cases = orders
        .into_iter()
        .flat_map(|order| [(order, true), (order, false)]);
    for (order, is_moved) in cases {
        let (macs, _folder, tab) = come_back_on_another_page(is_moved);
        let [a, b, c] = &macs;
        if !is_moved {
            make(a, Change::Renames);
        }
        sync_in_order(&macs, order);
        settle(&[b, c]);
        assert_eq!(own_addresses(&macs), [[MAIL]; 3], "{order}");
        settle(&[a, b, c]);
        assert_eq!(own_addresses(&macs), [[MAIL]; 3], "{order}, all");
        go_on(a, &tab, NEWS, true);
        settle(&[a, b, c]);
        assert_eq!(own_addresses(&macs), [[MAIL]; 3], "{order}, going on");
    }
}

#[test]
fn a_returned_pins_address_stays_or_changes_as_people_want_before_the_second_sync() {
    for sets_the_address in [false, true] {
        let (macs, _folder, _tab) = come_back_on_another_page(true);
        let [a, b, c] = &macs;
        sync_in_order(&macs, "ab");
        let s = b.store.snapshot();
        let members = pinned_group_members(&s.groups);
        let mut pins = s
            .tabs
            .values()
            .filter(|t| members.contains(&t.id) && t.pin_home() != DOCS);
        let on_b = pins.next().expect("the pin is back").id.clone();
        let want = if sets_the_address {
            let (tab, url) = (on_b, Some(CHANGED.into()));
            edit(b, Action::SetPinnedUrl { tab, url });
            CHANGED
        } else {
            go_on(b, &on_b, NEWS, true);
            MAIL
        };
        sync_in_order(&macs, "bbc");
        settle(&[a, b, c]);
        assert_eq!(
            own_addresses(&macs),
            [[want]; 3],
            "sets it {sets_the_address}"
        );
    }
}

#[test]
fn a_removed_pin_that_was_only_browsed_on_offline_stays_removed_with_its_page_open() {
    for order in ["abc", "abbcc", "accbb"] {
        let (macs, _folder, tab) = come_back_on_another_page(false);
        let [a, b, c] = &macs;
        sync_in_order(&macs, order);
        settle(&[a, b, c]);
        assert_eq!(
            own_addresses(&macs),
            [const { Vec::<String>::new() }; 3],
            "{order}"
        );
        assert_eq!(a.store.snapshot().tabs[&tab].url, CHANGED, "{order}");
    }
}

#[test]
fn a_pin_that_leaves_its_folder_takes_no_address_record_along() {
    let (macs, _folder) = three_with_a_folder(false, false);
    let [a, b, c] = &macs;
    put_into(a, "New");
    settle(&[a, b, c]);
    let tab = pinned_tab(b, MAIL);
    let tabs = vec![tab.clone()];
    edit(b, Action::RemoveFromGroups { tabs });
    let pin = Some(TabPin::Row);
    edit(b, Action::SetPin { tab, pin });
    settle(&[b, a, c]);
    settle(&[a, b, c]);
    for m in &macs {
        let inner = m.engine.inner.lock();
        let records = inner.scopes.values().flat_map(|scope| scope.records.iter());
        let mut homes = records.filter(|(key, _)| key.starts_with(PIN_HOME));
        assert!(
            homes.all(|(_, record)| record.v.is_null() || record.v == DOCS),
            "{}",
            m.name
        );
    }
}

#[test]
fn an_address_is_never_sent_again_for_a_pin_that_stays_removed() {
    for order in ["a", "b", "ab", "ba", "aab", "abcabc"] {
        let (macs, _folder) = three_with_a_folder(false, false);
        let [a, b, c] = &macs;
        put_into(a, "New");
        settle(&[a, b, c]);
        let key = pinned_tab(a, MAIL);
        unpin_by_hand(c);
        settle(&[c]);
        sync_in_order(&macs, order);
        for m in &macs {
            let inner = m.engine.inner.lock();
            for scope in inner.scopes.values() {
                let is_there = |prefix: &str| {
                    let record = scope.records.get(&format!("{prefix}{key}"));
                    record.is_some_and(|record| !record.v.is_null())
                };
                let [pin, own] = [PIN_TAB, PIN_HOME].map(is_there);
                assert!(
                    pin || !own,
                    "{order}, {}: an address without its pin",
                    m.name
                );
            }
        }
    }
}

type Files = BTreeMap<std::path::PathBuf, Vec<u8>>;

fn files_in(folder: &std::path::Path) -> Files {
    let mut files = Files::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_in(&path));
        } else {
            let bytes = std::fs::read(&path).unwrap();
            files.insert(path, bytes);
        }
    }
    files
}

fn put_files(folder: &std::path::Path, files: &Files) {
    for path in files_in(folder)
        .keys()
        .filter(|path| !files.contains_key(*path))
    {
        std::fs::remove_file(path).unwrap();
    }
    for (path, bytes) in files {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if std::fs::read(path).ok().as_ref() != Some(bytes) {
            std::fs::write(path, bytes).unwrap();
        }
    }
}

#[test]
fn a_pin_browsed_on_in_a_copy_of_the_folder_that_was_not_uploaded_keeps_its_address() {
    for case in 0..6 {
        let syncs_offline = [0, 1, 3][case % 3];
        let order = ["ab", "bab"][case / 3];
        let case = format!("{syncs_offline} syncs while offline, then {order}");
        let (macs, folder) = three_with_a_pin(PinPlace::Folder, false);
        let [a, b, c] = &macs;
        assert_eq!(own_addresses(&macs), [[MAIL]; 3], "{case}");
        let before = files_in(folder.path());
        unpin_by_hand(c);
        settle(&[c, b]);
        let uploaded = files_in(folder.path());
        wait_for_later_time(&macs);
        let tab = pinned_tab(a, MAIL);
        go_on(a, &tab, CHANGED, true);
        put_files(folder.path(), &before);
        a.cycles(syncs_offline);
        let mut both = uploaded;
        for (path, bytes) in files_in(folder.path()) {
            if before.get(&path) != Some(&bytes) {
                both.insert(path, bytes);
            }
        }
        put_files(folder.path(), &both);
        sync_in_order(&macs, order);
        sync_in_order(&macs, "bbc");
        settle(&[a, b, c]);
        let found = own_addresses(&macs);
        let is_back = syncs_offline > 0;
        let want = if is_back {
            vec![MAIL.to_owned()]
        } else {
            Vec::new()
        };
        assert!(found.iter().all(|own| *own == want), "{case}: {found:?}");
        assert_eq!(a.store.snapshot().tabs[&tab].url, CHANGED, "{case}");
    }
}

#[test]
fn a_tab_that_became_the_pin_again_sends_no_page_until_somebody_goes_on_in_it() {
    let mut replaced = Vec::new();
    for case in 0..8 {
        let [turned_off, was_loose, goes_on_later] = [1, 2, 4].map(|bit| case & bit != 0);
        let case = format!("off {turned_off}, loose before {was_loose}, goes on {goes_on_later}");
        let place = if was_loose {
            PinPlace::Loose
        } else {
            PinPlace::Folder
        };
        let (macs, folder) = three_with_a_pin(place, false);
        let [a, b, c] = &macs;
        let left = pinned_tab(b, MAIL);
        if turned_off {
            a.engine.stop(false);
        }
        show(a, &pinned_tab(a, MAIL), CHANGED, "Changed");
        unpin_by_hand(c);
        settle(&[c, b]);
        wait_for_later_time(&macs);
        put_into(a, "New");
        if turned_off {
            a.engine
                .enter_phrase(&pstr(folder.path()), &c.words())
                .unwrap();
        }
        for m in [a, a, c, b] {
            m.cycles(1);
        }
        assert_eq!(
            pinned_tab(b, MAIL),
            left,
            "{case}: the open tab is the pin again"
        );
        assert_eq!(b.store.snapshot().tabs[&left].url, MAIL, "{case}");
        show(c, &pinned_tab(c, MAIL), NEWS, "News");
        c.cycles(1);
        b.cycles(1);
        settle(&[a, b, c]);
        settle(&[a, b, c]);
        if page_told(a).0 != NEWS {
            replaced.push(format!("{case}: {:?}", page_told(a)));
        }
        if goes_on_later {
            show(b, &left, OTHER, "Other");
            settle(&[b, a, c]);
            assert_eq!(page_told(a).0, OTHER, "{case}: a real page is sent");
        }
        assert!(
            own_addresses(&macs).iter().all(|own| own == &[MAIL]),
            "{case}"
        );
    }
    assert!(replaced.is_empty(), "an older page won: {replaced:#?}");
}

#[test]
fn a_pin_that_outlives_its_folder_keeps_its_own_address() {
    for change in CHANGES {
        for order in ["ab", "ac", "aabc"] {
            let (macs, _folder) = three_with_a_pin(PinPlace::Loose, false);
            let [a, b, c] = &macs;
            put_into(a, "New");
            settle(&[a, b, c]);
            unpin_by_hand(c);
            c.cycles(1);
            wait_for_later_time(&macs);
            let tab = pinned_tab(a, MAIL);
            show(a, &tab, CHANGED, "Changed");
            make(a, change);
            sync_in_order(&macs, order);
            settle(&[a, b, c]);
            for m in &macs {
                let s = m.store.snapshot();
                let members = pinned_group_members(&s.groups);
                let homes: Vec<_> = s
                    .tabs
                    .values()
                    .filter(|t| t.pin.is_some() || members.contains(&t.id))
                    .map(|t| t.pin_home())
                    .filter(|home| *home != DOCS)
                    .collect();
                assert_eq!(homes, [MAIL], "{change:?}, {order}, {}", m.name);
            }
            assert_eq!(a.store.snapshot().tabs[&tab].url, CHANGED);
        }
    }
}

fn create_destination_folder(m: &Mac, tab: TabId) -> GroupId {
    let tabs = vec![tab];
    let (name, pinned) = ("Moved".into(), true);
    let made = m
        .store
        .dispatch(Action::GroupTabs { tabs, name, pinned })
        .unwrap();
    made.group.unwrap()
}

fn move_to_new_folder(m: &Mac, tab: TabId) {
    let group = create_destination_folder(m, tab);
    edit(
        m,
        Action::MoveGroup {
            group,
            before: None,
            pinned: true,
            parent: None,
        },
    );
}

#[test]
fn moving_a_pin_between_folders_keeps_the_page_from_another_computer() {
    let mut wrong = Vec::new();
    for existing in [false, true] {
        for edit_kind in [None, Some(Change::Renames), Some(Change::GivesAnIcon)] {
            let case = format!("existing {existing}, also {edit_kind:?}");
            let (macs, _folder) = three_with_a_pin(PinPlace::Folder, false);
            let [a, b, c] = &macs;
            let dest = existing.then(|| {
                let window = a.store.snapshot().tabs[&pinned_tab(a, MAIL)]
                    .window_id
                    .clone();
                let group = create_destination_folder(a, open(a, &window, OTHER));
                settle(&[a, b, c]);
                group
            });
            let on_a = pinned_tab(a, MAIL);
            show(a, &on_a, CHANGED, "Changed");
            settle(&[a, b, c]);
            show(b, &pinned_tab(b, MAIL), NEWS, "News");
            settle(&[b, a, c]);
            assert_eq!(a.store.snapshot().tabs[&on_a].url, CHANGED, "{case}");
            assert_eq!(page_told(c), (NEWS.to_owned(), "News".to_owned()), "{case}");
            match dest {
                Some(group) => {
                    let tabs = vec![on_a];
                    edit(a, Action::DropIntoGroup { group, tabs });
                }
                None => move_to_new_folder(a, on_a),
            }
            if let Some(change) = edit_kind {
                make(a, change);
            }
            settle(&[a, b, c]);
            for m in &macs {
                if !has(m, Change::Moves) {
                    wrong.push(format!("{case}: {} missed the move", m.name));
                }
                if edit_kind.is_some_and(|change| !has(m, change)) {
                    wrong.push(format!("{case}: {} missed {edit_kind:?}", m.name));
                }
                if page_told(m) != (NEWS.to_owned(), "News".to_owned()) {
                    wrong.push(format!("{case}: {} told {:?}", m.name, page_told(m)));
                }
            }
            if c.store.snapshot().tabs[&pinned_tab(c, MAIL)].url != NEWS {
                wrong.push(format!(
                    "{case}: c shows {}",
                    c.store.snapshot().tabs[&pinned_tab(c, MAIL)].url
                ));
            }
            assert_eq!(
                a.store.snapshot().tabs[&pinned_tab(a, MAIL)].url,
                CHANGED,
                "{case}"
            );
        }
    }
    assert!(wrong.is_empty(), "lost page: {wrong:#?}");
}

#[test]
fn moving_a_pin_between_folders_while_also_going_on_sends_the_new_page() {
    let (macs, _folder) = three_with_a_pin(PinPlace::Folder, false);
    let [a, b, c] = &macs;
    show(b, &pinned_tab(b, MAIL), NEWS, "News");
    settle(&[b, a, c]);
    let on_a = pinned_tab(a, MAIL);
    show(a, &on_a, CHANGED, "Changed");
    move_to_new_folder(a, on_a);
    settle(&[a, b, c]);
    for m in &macs {
        assert!(has(m, Change::Moves), "{}", m.name);
        assert_eq!(
            page_told(m),
            (CHANGED.to_owned(), "Changed".to_owned()),
            "{}",
            m.name
        );
    }
}

#[test]
fn moving_a_pin_out_of_a_folder_still_sends_its_own_address() {
    let (macs, _folder) = three_with_a_pin(PinPlace::Folder, false);
    let [a, b, c] = &macs;
    let on_a = pinned_tab(a, MAIL);
    show(a, &on_a, CHANGED, "Changed");
    settle(&[a, b, c]);
    show(b, &pinned_tab(b, MAIL), NEWS, "News");
    settle(&[b, a, c]);
    let tabs = vec![on_a];
    edit(a, Action::DropPinnedRows { tabs, before: None });
    settle(&[a, b, c]);
    for m in &macs {
        let on_m = pinned_tab(m, MAIL);
        assert!(m.store.snapshot().tabs[&on_m].pin.is_some(), "{}", m.name);
        assert_eq!(page_told(m).0, MAIL, "{}", m.name);
    }
}

#[test]
fn moving_a_loose_pin_into_a_folder_after_its_address_changed_sends_the_open_page() {
    let (macs, _folder) = three_with_a_pin(PinPlace::Loose, false);
    let [a, b, c] = &macs;
    let (tab, url) = (pinned_tab(b, MAIL), Some(NEWS.into()));
    edit(b, Action::SetPinnedUrl { tab, url });
    settle(&[b, a, c]);
    let on_a = pinned_tab(a, NEWS);
    assert_eq!(a.store.snapshot().tabs[&on_a].url, MAIL);
    let tabs = vec![on_a];
    let (name, pinned) = ("Moved".into(), true);
    edit(a, Action::GroupTabs { tabs, name, pinned });
    settle(&[a, b, c]);
    for m in &macs {
        let s = m.store.snapshot();
        let tab = pinned_tab(m, NEWS);
        assert!(pinned_group_members(&s.groups).contains(&tab), "{}", m.name);
        assert_eq!(page_told_for(m, NEWS).0, MAIL, "{}", m.name);
    }
}
