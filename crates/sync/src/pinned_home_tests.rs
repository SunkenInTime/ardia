use std::sync::Arc;

use serde_json::{Value, json};
use state::closed::ParkedPins;
use state::sync_engine::scope::{
    Adapter, ApplyRecords, ExtractContext, ScopeState, SyncRecord, start_rebase,
};
use state::sync_engine::{IndexMap, IndexSet};
use state::tabs::BLANK_ADDRESS;

use super::adapters::pinned::PIN_HOME;
use super::adapters::pinned::small::HomesAdapter;
use super::adapters::tests_support::{MemoryTransport, run_cycle};
use super::adapters::{FromSession, InTodaysNames};
use super::rebase_tests::default_profile;
use super::tests::{Mac, mac};

const MAIL: &str = "https://mail.example/";

fn park(m: &Mac, tabs: Value) {
    let parked: ParkedPins = serde_json::from_value(json!({"tabs": tabs, "groups": []})).unwrap();
    let mut s = (*m.store.snapshot()).clone();
    Arc::make_mut(&mut s.persisted)
        .parked_pins
        .insert(default_profile(), parked);
    m.store.replace(s);
}

fn homes(m: &Mac) -> HomesAdapter {
    let cycle = m.engine.context(&m.engine.inner.lock(), &m.name, None);
    HomesAdapter::new(&cycle, &default_profile())
}

fn parked_home(m: &Mac, id: &str) -> Option<String> {
    let s = m.store.snapshot();
    let parked = &s.persisted.parked_pins[&default_profile()];
    let tab = parked.tabs.iter().find(|t| t.id == id).unwrap();
    tab.snapshot.pinned_url.clone()
}

#[test]
fn a_parked_pin_with_a_blank_home_never_syncs_about_blank_out() {
    let m = mac("blank-home-out");
    park(
        &m,
        json!([
            {"id": "blank", "groupId": "g", "profileId": "default", "url": BLANK_ADDRESS, "pinnedUrl": BLANK_ADDRESS},
            {"id": "blank-page", "groupId": "g", "profileId": "default", "url": BLANK_ADDRESS},
            {"id": "mail", "groupId": "g", "profileId": "default", "url": BLANK_ADDRESS, "pinnedUrl": MAIL},
        ]),
    );
    let extraction = homes(&m)
        .extract(&ExtractContext::new(&ScopeState::default(), 0))
        .unwrap();
    let offered: Vec<(&str, &Value)> = extraction
        .values
        .iter()
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    assert_eq!(
        offered,
        vec![(format!("{PIN_HOME}mail").as_str(), &json!(MAIL))]
    );
}

#[test]
fn a_parked_pin_with_a_blank_home_takes_the_synced_one() {
    let m = mac("blank-home-in");
    park(
        &m,
        json!([{"id": "blank", "groupId": "g", "profileId": "default", "url": BLANK_ADDRESS, "pinnedUrl": BLANK_ADDRESS}]),
    );
    let key = format!("{PIN_HOME}blank");
    let mut scope = ScopeState::default();
    scope
        .base
        .insert(key.clone(), json!("https://older.example/").to_string());
    scope.records.insert(
        key.clone(),
        SyncRecord {
            h: "0000000000002-0000-other".into(),
            v: json!(MAIL),
            o: ("other".into(), 2),
        },
    );
    let held = || false;
    let records = ApplyRecords::new(&scope, 2, 0, true, &held);
    let visible: IndexMap<String, Value> = [(key.clone(), json!(MAIL))].into_iter().collect();
    let changed: IndexSet<String> = [key].into_iter().collect();
    homes(&m).apply(&visible, &changed, &records);
    assert_eq!(parked_home(&m, "blank").as_deref(), Some(MAIL));
}

fn record(home: &str) -> SyncRecord {
    SyncRecord {
        h: "0000000000002-0000-other".into(),
        v: json!(home),
        o: ("other".into(), 2),
    }
}

const REFUSED: [&str; 7] = [
    "javascript:alert(1)",
    "data:text/html,hi",
    "file:///tmp/a.html",
    "chrome://settings",
    "ardia://settings",
    "https://",
    "https:// x",
];
const EDITED: &str = "https://edited.example/";

fn grouped(tabs: &[(&str, &str)]) -> Value {
    tabs.iter()
        .map(|(id, home)| json!({"id": id, "groupId": "g", "profileId": "default", "url": home, "pinnedUrl": home}))
        .collect()
}

fn cycle(m: &Mac, folder: &MemoryTransport, scope: &mut ScopeState) {
    let as_in_the_app = FromSession(Box::new(InTodaysNames(homes(m))));
    run_cycle(
        folder,
        "homes",
        scope,
        "here",
        vec![Box::new(as_in_the_app)],
    );
}

#[test]
fn a_home_that_is_no_web_page_changes_nothing_here_or_elsewhere() {
    let key = format!("{PIN_HOME}mail");
    let start = state::store::now_ms() - 1_000;
    for before in [None, Some(MAIL)] {
        for refused in REFUSED {
            let m = mac("refused-home");
            park(&m, grouped(&[("mail", MAIL)]));
            let folder = MemoryTransport::default();
            let mut scope = ScopeState::default();
            if let Some(before) = before {
                folder.inject_at("homes", "other", start, vec![(key.as_str(), json!(before))]);
                cycle(&m, &folder, &mut scope);
            }
            folder.inject_at(
                "homes",
                "other",
                start + 1,
                vec![(key.as_str(), json!(refused))],
            );
            let offered = folder.all_ops();
            for _ in 0..3 {
                cycle(&m, &folder, &mut scope);
                assert_eq!(parked_home(&m, "mail").as_deref(), Some(MAIL), "{refused}");
                assert_eq!(folder.all_ops(), offered, "{refused}: nothing is sent out");
                assert!(scope.unapplied.is_empty(), "{refused} is settled");
            }
            park(&m, grouped(&[("mail", EDITED)]));
            cycle(&m, &folder, &mut scope);
            assert_eq!(parked_home(&m, "mail").as_deref(), Some(EDITED));
            assert_eq!(
                folder.all_ops().last(),
                Some(&(key.clone(), json!(EDITED))),
                "{refused}: a home set here later goes out"
            );
        }
    }
}

#[test]
fn a_refused_home_of_a_tab_not_here_yet_is_never_overwritten() {
    let key = format!("{PIN_HOME}mail");
    let m = mac("refused-home-early");
    park(&m, grouped(&[]));
    let folder = MemoryTransport::default();
    let mut scope = ScopeState::default();
    folder.inject("homes", "other", vec![(key.as_str(), json!(REFUSED[0]))]);
    let offered = folder.all_ops();
    cycle(&m, &folder, &mut scope);
    park(&m, grouped(&[("mail", MAIL)]));
    cycle(&m, &folder, &mut scope);
    assert_eq!(parked_home(&m, "mail").as_deref(), Some(MAIL));
    assert_eq!(folder.all_ops(), offered);
}

#[test]
fn a_home_changed_here_just_before_a_refused_one_applies_still_goes_out() {
    let key = format!("{PIN_HOME}mail");
    let m = mac("refused-home-edit");
    park(&m, grouped(&[("mail", EDITED)]));
    let mut scope = ScopeState::default();
    scope.base.insert(key.clone(), json!(MAIL).to_string());
    scope.records.insert(key.clone(), record(REFUSED[0]));
    let held = || false;
    let records = ApplyRecords::new(&scope, 2, 0, true, &held);
    let visible: IndexMap<String, Value> = [(key.clone(), json!(REFUSED[0]))].into_iter().collect();
    let changed: IndexSet<String> = [key.clone()].into_iter().collect();
    assert!(homes(&m).apply(&visible, &changed, &records));
    assert_eq!(
        records.settled_values().get(&key),
        Some(&Some(json!(MAIL))),
        "the change made here still differs from what was agreed"
    );
}

#[test]
fn a_refused_home_never_keeps_a_rebase_open_so_other_homes_set_here_stay() {
    let (mail, docs) = (format!("{PIN_HOME}mail"), format!("{PIN_HOME}docs"));
    let web = "https://docs.example/";
    let start = state::store::now_ms() - 1_000;
    let m = mac("refused-home-rebase");
    park(&m, grouped(&[("mail", MAIL), ("docs", web)]));
    let folder = MemoryTransport::default();
    let mut scope = ScopeState::default();
    let both = vec![(mail.as_str(), json!(MAIL)), (docs.as_str(), json!(web))];
    folder.inject_at("homes", "other", start, both);
    cycle(&m, &folder, &mut scope);
    folder.inject_at(
        "homes",
        "other",
        start + 1,
        vec![(mail.as_str(), json!(REFUSED[0]))],
    );
    start_rebase(&mut scope, None);
    cycle(&m, &folder, &mut scope);
    assert_eq!(scope.rebase, Some(vec![PIN_HOME.to_owned()]));
    let offered = folder.all_ops().len();
    park(&m, grouped(&[("mail", MAIL), ("docs", EDITED)]));
    cycle(&m, &folder, &mut scope);
    assert_eq!(parked_home(&m, "docs").as_deref(), Some(EDITED));
    assert_eq!(parked_home(&m, "mail").as_deref(), Some(MAIL));
    assert_eq!(
        folder.all_ops()[offered..],
        [(docs, json!(EDITED))],
        "only the home set here goes out"
    );
}

#[test]
fn web_homes_and_the_new_tab_page_still_sync() {
    let key = format!("{PIN_HOME}mail");
    for (offered, shown) in [
        ("https://b.example/", "https://b.example/"),
        ("HTTP://b.example/", "HTTP://b.example/"),
        ("chrome://newtab/", state::tabs::NEW_TAB_ADDRESS),
    ] {
        let m = mac("web-home");
        park(
            &m,
            json!([{"id": "mail", "groupId": "g", "profileId": "default", "url": MAIL, "pinnedUrl": MAIL}]),
        );
        let mut scope = ScopeState::default();
        scope.base.insert(key.clone(), json!(MAIL).to_string());
        scope.records.insert(key.clone(), record(offered));
        let held = || false;
        let records = ApplyRecords::new(&scope, 2, 0, true, &held);
        let visible: IndexMap<String, Value> =
            [(key.clone(), json!(offered))].into_iter().collect();
        let changed: IndexSet<String> = [key.clone()].into_iter().collect();
        assert!(homes(&m).apply(&visible, &changed, &records));
        assert_eq!(parked_home(&m, "mail").as_deref(), Some(shown));
        assert!(records.deferred_keys().is_empty());
    }
}

#[test]
fn an_incoming_web_home_never_replaces_a_local_file_during_rebase() {
    let file = "file:///private/Taxes.pdf";
    for rebasing in [false, true] {
        for old in [None, Some(MAIL)] {
            let m = mac("local-file-home");
            park(&m, grouped(&[("file", file)]));
            let key = format!("{PIN_HOME}file");
            let mut scope = ScopeState::default();
            if let Some(old) = old {
                scope.base.insert(key.clone(), json!(old).to_string());
            }
            scope.records.insert(key.clone(), record(EDITED));
            let mut records = ApplyRecords::new(&scope, 2, 0, true, &|| false);
            records.rebasing = rebasing;
            let visible = [(key.clone(), json!(EDITED))].into_iter().collect();
            let changed = [key].into_iter().collect();
            assert!(homes(&m).apply(&visible, &changed, &records));
            assert_eq!(parked_home(&m, "file").as_deref(), Some(file));
            assert!(
                homes(&m)
                    .extract(&ExtractContext::new(&scope, 2))
                    .unwrap()
                    .values
                    .is_empty()
            );
        }
    }
}
