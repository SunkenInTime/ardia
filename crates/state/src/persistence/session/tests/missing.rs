use super::*;
use crate::BrowserState;
use crate::actions::Action;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saved {
    No,
    Empty,
    Whole,
    InPart,
    Damaged,
}

use Saved::{Damaged, Empty, InPart, No, Whole};

fn page(name: &str) -> String {
    format!("https://{name}.test/")
}

fn session_of(name: &str, saved: Saved) -> Option<String> {
    let mut doc = if saved == Empty {
        whole(&[""])
    } else {
        whole(&[&page(name)])
    };
    doc["closedTabs"] = json!([{
        "id": "c1", "windowId": "w1", "index": 1, "closedAt": 3,
        "tab": {"url": page("closed"), "title": "Closed", "profileId": "default"}
    }]);
    doc["leftHistories"] = json!([{"profileId": "default", "key": "gone", "cleared": true}]);
    if saved == InPart {
        doc["tabs"].as_array_mut().unwrap().push(json!({"id": 5}));
    }
    match saved {
        No => None,
        Empty | Whole | InPart => Some(doc.to_string()),
        Damaged => Some("{\"version\": 12, \"tabs\": ".to_owned()),
    }
}

fn put(dir: &DataDir, name: &str, body: Option<String>) {
    if let Some(body) = body {
        dir.write_atomic(name, body.as_bytes()).unwrap();
    }
}

fn copy_of(name: &str, saved: Saved, days: i64) -> Option<String> {
    let at = NOW - days * BACKUP_EVERY_MS;
    session_of(name, saved).map(|session| format!("{{\"backupAt\":{at},\"session\":{session}}}"))
}

fn expected(
    session: Saved,
    recovery: Saved,
    newer: Saved,
    older: Saved,
    taken: bool,
) -> Option<&'static str> {
    if matches!(session, Empty | Whole | InPart) {
        return Some("session");
    }
    if matches!(recovery, Empty | Whole) {
        return Some("recovery");
    }
    let missing = session == No;
    if missing && recovery == InPart {
        return Some("recovery");
    }
    let copies = [("newer", newer), ("older", older)];
    let another_has_pages = copies
        .iter()
        .any(|(_, saved)| matches!(saved, Whole | InPart));
    let passed_over = missing && another_has_pages;
    let first = |wanted: &[Saved]| {
        let found = copies.iter().find(|(_, saved)| wanted.contains(saved));
        found.map(|(name, _)| *name)
    };
    let complete: &[Saved] = if passed_over {
        &[Whole]
    } else {
        &[Empty, Whole]
    };
    if missing && taken {
        return None;
    }
    let in_part = (recovery == InPart).then_some("recovery");
    first(complete).or(in_part).or_else(|| first(&[InPart]))
}

#[test]
fn every_mix_of_files_opens_the_session_it_should() {
    let every = [No, Empty, Whole, InPart, Damaged];
    let (mut opened_a_copy, mut stayed_empty) = (0, 0);
    let mixes = 5_usize.pow(4) * 2;
    for index in 0..mixes * 4 {
        let forms = index / mixes;
        let index = index % mixes;
        let form = |copy: Option<String>, which: usize| {
            let tables = (forms >> which) & 1 == 1;
            copy.map(|copy| if tables { in_tables(copy) } else { copy })
        };
        let pick = |place: u32| every[index / 5_usize.pow(place) % 5];
        let (session, recovery, newer, older) = (pick(0), pick(1), pick(2), pick(3));
        let taken = index >= 5_usize.pow(4);
        let case = format!(
            "session {session:?}, recovery {recovery:?}, newer copy {newer:?}, older copy {older:?}, taken by the guard {taken}, tables {forms}"
        );
        let folder = tempfile::tempdir().unwrap();
        let dir = DataDir::new(folder.path());
        put(&dir, SESSION, session_of("session", session));
        put(&dir, RECOVERY_SESSION, session_of("recovery", recovery));
        put(
            &dir,
            "session-backup-1.json",
            form(copy_of("older", older, 2), 0),
        );
        put(
            &dir,
            "session-backup-2.json",
            form(copy_of("newer", newer, 1), 1),
        );
        let options = LoadOptions {
            guard_took_session: taken,
            ..LoadOptions::default()
        };
        let loaded = load(&dir, options, NOW, |data| (data, 0));
        let expected = expected(session, recovery, newer, older, taken);
        let opened = loaded.value.tabs.values().next().map(|tab| tab.url.clone());
        let kind = |name: &str| match name {
            "session" => session,
            "recovery" => recovery,
            "newer" => newer,
            _ => older,
        };
        let shown = |name| match kind(name) {
            Empty => String::new(),
            _ => page(name),
        };
        assert_eq!(opened, expected.map(shown), "{case}");
        let backup = |name: &str| match &loaded.report.source {
            SessionSource::Backup { name: from, .. } => from == name,
            _ => false,
        };
        assert!(
            match expected {
                None => loaded.report.source == SessionSource::Fresh,
                Some("session") => loaded.report.source == SessionSource::Primary,
                Some("recovery") => backup(RECOVERY_SESSION),
                Some("newer") => backup("session-backup-2.json"),
                Some(_) => backup("session-backup-1.json"),
            },
            "{case}: {:?}",
            loaded.report.source
        );
        assert_eq!(
            loaded.report.source == SessionSource::Fresh,
            expected.is_none(),
            "{case}"
        );
        let from_a_copy = matches!(expected, Some("newer" | "older"));
        let closed = usize::from(expected.is_some() && !(from_a_copy && session == No));
        assert_eq!(loaded.value.closed.tabs.len(), closed, "{case}");
        assert_eq!(
            loaded.value.closed.left_histories.len(),
            usize::from(expected.is_some()),
            "{case}: histories still to be deleted"
        );
        opened_a_copy += usize::from(from_a_copy && session == No);
        stayed_empty += usize::from(expected.is_none());
    }
    assert!(opened_a_copy > 0 && stayed_empty > 0);
}

#[test]
fn a_missing_session_passes_over_copies_without_tabs_and_pins() {
    let mut new_tab = whole(&["chrome://newtab/"]);
    new_tab["settings"]["pageFrame"] = json!(8);
    let mut no_tab = whole(&[]);
    no_tab["windows"] = json!([]);
    for empty in [new_tab, no_tab] {
        let folder = tempfile::tempdir().unwrap();
        let dir = DataDir::new(folder.path());
        put(&dir, "session-backup-1.json", copy_of("kept", Whole, 9));
        for day in 2..=6 {
            let name = format!("{DAILY_BACKUP}{day}.json");
            put_backup(&dir, &name, NOW - (8 - day) * BACKUP_EVERY_MS, &empty);
        }
        let (data, report, _) = load_plain(&dir);
        assert_eq!(data.tabs[&TabId::new("t1")].url, page("kept"));
        assert!(
            matches!(&report.source, SessionSource::Backup { name, .. } if name == "session-backup-1.json")
        );

        dir.remove("session-backup-1.json").unwrap();
        let (_, report, _) = load_plain(&dir);
        assert!(
            matches!(&report.source, SessionSource::Backup { name, .. } if name == "session-backup-6.json"),
            "with no other copy, the newest empty one opens: {:?}",
            report.source
        );
    }
}

fn as_tables(mut session: Value) -> Value {
    for key in ["windows", "tabs", "groups", "splits"] {
        let rows = session[key].as_array().unwrap().clone();
        let table = rows
            .into_iter()
            .map(|row| (row["id"].to_string().replace('"', ""), row));
        session[key] = Value::Object(table.collect());
    }
    session
}

fn in_tables(copy: String) -> String {
    let Ok(mut doc) = serde_json::from_str::<Value>(&copy) else {
        return copy;
    };
    doc["session"] = as_tables(doc["session"].take());
    doc.to_string()
}

#[test]
fn copies_that_keep_their_rows_in_tables_count_like_any_other() {
    let empty = whole(&[""]);
    let [older, newer] = ["older", "newer"].map(|name| whole(&[&page(name)]));
    for (first, second, opened) in [
        (as_tables(older.clone()), empty.clone(), "older"),
        (older.clone(), as_tables(empty), "older"),
        (older.clone(), as_tables(newer.clone()), "newer"),
        (as_tables(older), newer, "newer"),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let dir = DataDir::new(folder.path());
        put_backup(&dir, "session-backup-1.json", NOW - 2, &first);
        put_backup(&dir, "session-backup-2.json", NOW - 1, &second);
        let (data, report, _) = load_plain(&dir);
        assert_eq!(data.tabs[&TabId::new("t1")].url, page(opened), "{report:?}");
        assert_eq!(report.dropped_rows, 0);
    }
}

#[test]
fn rejected_pages_and_pins_do_not_displace_a_newer_empty_copy() {
    let empty = whole(&[""]);
    let mut invalid = empty.clone();
    invalid["tabs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": 5, "url": page("lost")}));
    let mut unknown = whole(&["", &page("lost")]);
    unknown["tabs"][1]["profileId"] = json!("gone");
    let mut pin = empty.clone();
    pin["tabs"][0]["pin"] = json!({"as": "invalid"});
    let mut parked = empty.clone();
    parked["parkedPins"]["default"] = json!({"tabs": [{}], "groups": []});
    let mut gone = empty.clone();
    gone["parkedPins"]["gone"] = json!({
        "tabs": [{"id": "p1", "url": page("lost"), "profileId": "gone"}], "groups": []
    });
    for rejected in [invalid, unknown, pin, parked, gone] {
        for older in [rejected.clone(), as_tables(rejected)] {
            let folder = tempfile::tempdir().unwrap();
            let dir = DataDir::new(folder.path());
            put_backup(&dir, "session-backup-1.json", NOW - 2, &older);
            put_backup(&dir, "session-backup-2.json", NOW - 1, &empty);
            let loaded = load(&dir, LoadOptions::default(), NOW, |data| {
                BrowserState::hydrate(data, NOW)
            });
            assert!(
                matches!(&loaded.report.source, SessionSource::Backup { name, .. } if name == "session-backup-2.json"),
                "{:?}: {older}",
                loaded.report
            );
        }
    }
}

#[test]
fn the_pages_counted_for_recovery_survive_window_and_profile_repairs() {
    for case in 0..4096 {
        let url = ["", "chrome://newtab/", "about:blank", "https://kept.test/"][case % 4];
        let mut doc = whole(&[url]);
        if case & 4 != 0 {
            doc["tabs"][0]["pin"] = json!({"as": "row"});
        }
        if case & 8 != 0 {
            doc["tabs"][0]["windowId"] = json!("lost");
        }
        if case & 16 != 0 {
            doc["tabs"][0]["profileId"] = json!("gone");
        }
        if case & 32 != 0 {
            doc["profiles"] = json!({});
        }
        let mut group = json!({
            "id": "g1", "windowId": "w1", "profileId": "default", "tabIds": ["t1"],
            "pinned": case & 64 != 0
        });
        if case & 128 != 0 {
            group["windowId"] = json!("lost");
        }
        if case & 256 != 0 {
            group["profileId"] = json!("gone");
        }
        if case & 512 != 0 {
            group["parentId"] = json!("outer");
            doc["groups"] = json!([{
                "id": "outer", "windowId": "w1", "profileId": "default", "tabIds": ["t1"]
            }]);
        }
        doc["groups"].as_array_mut().unwrap().push(group);
        let closed_window = case & 1024 != 0;
        let marked = case & 2048 != 0;
        if closed_window {
            doc["closedWindows"] = json!([{
                "id": "cw1", "closedAt": 2, "lastWindow": marked, "window": {"profileId": "default"},
                "tabs": [{"url": page("waiting"), "title": "", "profileId": "default"}]
            }]);
        }
        let (data, _) = session_from_doc(doc.as_object().unwrap().clone(), LoadOptions::default());
        let counted = data.holds_pages();
        let waiting = data.window_to_reopen().is_some();
        let state = BrowserState::from_session(data, NOW);
        let reopens = closed_window && marked && state.main_window_for(None).is_none();
        assert_eq!(waiting, reopens, "case {case}: {doc}");
        let recovered = state.tabs.values().any(|tab| {
            state.in_pinned_container(tab.id.as_str()) || !crate::tabs::is_new_tab_url(&tab.url)
        });
        assert_eq!(counted, recovered || reopens, "case {case}: {doc}");
    }
}

#[test]
fn only_a_newer_explicit_denial_can_override_the_recovered_control_setting() {
    let keys = ["cliControl", "allowJavaScriptFromAppleEvents"];
    for case in 0..4096 {
        let mut control = ControlChoices::default();
        let mut latest = [None; 2];
        for shift in [0, 4, 8] {
            let mut data = SessionData::default();
            let choices = [(case >> shift) & 3, (case >> (shift + 2)) & 3];
            let on = choices.map(|choice| choice & 1 == 1);
            data.settings.cli_control = on[0];
            data.settings.allow_javascript_from_apple_events = on[1];
            for (i, key) in keys.into_iter().enumerate() {
                data.settings_meta.chosen.push(key.to_owned());
                if choices[i] < 2 {
                    data.settings_meta.inferred.push(key.to_owned());
                } else {
                    latest[i].get_or_insert(on[i]);
                }
            }
            control.keep_denials(&mut data);
            let enabled = [
                data.settings.cli_control,
                data.settings.allow_javascript_from_apple_events,
            ];
            for (i, key) in keys.into_iter().enumerate() {
                assert_eq!(
                    enabled[i],
                    on[i] && latest[i] != Some(false),
                    "{key}, case {case}, shift {shift}"
                );
                assert_eq!(
                    data.settings_meta.chosen_here(key),
                    choices[i] >= 2 || latest[i] == Some(false)
                );
            }
        }
    }
}

#[test]
fn recovering_older_pages_keeps_newer_control_denials_independently() {
    let apple = "allowJavaScriptFromAppleEvents";
    let mut older = whole(&[&page("kept")]);
    older["settings"]["cliControl"] = json!(true);
    older["settings"][apple] = json!(true);
    older["settingsMeta"] = json!({
        "chosen": ["pageFrame", "cliControl", apple], "inferred": ["cliControl", apple],
        "chosenAt": {"pageFrame": 1, "cliControl": 2}, "choiceRevisions": {"cliControl": 1}
    });
    let mut middle = whole(&[""]);
    middle["settings"][apple] = json!(false);
    middle["settings"]["cliControl"] = json!(true);
    middle["settingsMeta"] = json!({
        "chosen": [apple, "cliControl"], "chosenAt": {(apple): 2}, "choiceRevisions": {(apple): 4}
    });
    let mut newer = whole(&[""]);
    newer["settings"]["cliControl"] = json!(false);
    newer["settingsMeta"] = json!({
        "chosen": ["cliControl"], "chosenAt": {"cliControl": 3}, "choiceRevisions": {"cliControl": 2}
    });
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    put_backup(&dir, "session-backup-1.json", NOW - 3, &older);
    put_backup(&dir, "session-backup-2.json", NOW - 2, &middle);
    put_backup(&dir, "session-backup-3.json", NOW - 1, &newer);
    let mut loaded = load(&dir, LoadOptions::default(), NOW, |data| {
        BrowserState::hydrate(data, NOW)
    });
    assert_eq!(loaded.value.tabs[&TabId::new("t1")].url, page("kept"));
    loaded
        .files
        .save(&loaded.value.session_json(), NOW)
        .unwrap();
    let (data, _, _) = load_plain(&dir);
    assert!(!data.settings.cli_control);
    assert!(data.settings_meta.chosen_here("cliControl"));
    assert_eq!(data.settings_meta.chosen_at["cliControl"], 3.0);
    assert_eq!(data.settings_meta.choice_revision("cliControl"), 2);
    assert!(!data.settings.allow_javascript_from_apple_events);
    assert!(data.settings_meta.chosen_here(apple));
    assert_eq!(data.settings_meta.chosen_at[apple], 2.0);
    assert_eq!(data.settings_meta.choice_revision(apple), 4);
    assert_eq!(data.settings_meta.chosen_at["pageFrame"], 1.0);
}

fn after(state: BrowserState, actions: Vec<Action>) -> BrowserState {
    static LAUNCHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let launch = LAUNCHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let ids = crate::ids::IdGen::with_launch(format!("last{launch}"));
    actions.into_iter().fold(state, |state, action| {
        state.reduce(action, NOW, &ids).unwrap().0
    })
}

fn close(window: &WindowId) -> Action {
    Action::CloseWindow {
        window: window.clone(),
    }
}

fn open_a_window_with(name: &str) -> Action {
    Action::OpenWindow {
        kind: crate::windows::WindowKind::Main,
        profile: None,
        url: Some(page(name)),
        frame: None,
    }
}

fn with_its_last_window_closed(doc: &Value) -> BrowserState {
    let (data, _) = session_from_doc(doc.as_object().unwrap().clone(), LoadOptions::default());
    let first = WindowId::new("w1");
    let state = after(
        BrowserState::from_session(data, NOW),
        vec![open_a_window_with("earlier")],
    );
    let earlier = state.windows.keys().find(|id| **id != first).cloned();
    let close_tab = Action::CloseTabs {
        tabs: vec![TabId::new("t2")],
        last_closes_window: false,
    };
    let steps = vec![close(&earlier.unwrap()), close_tab, close(&first)];
    let state = after(state, steps);
    let marks: Vec<bool> = state.closed.windows.iter().map(|w| w.last_window).collect();
    assert_eq!(marks, [false, true]);
    assert!(state.windows.is_empty() && state.closed.tabs.len() == 1);
    state
}

fn two_tabs() -> Value {
    whole(&[&page("kept"), &page("closed-before")])
}

fn copy_in_form(state: &BrowserState, tables: bool) -> Value {
    let mut state = state.clone();
    std::sync::Arc::make_mut(&mut state.persisted).row_tables = tables;
    let copy: Value = serde_json::from_str(&state.session_json()).unwrap();
    assert_eq!(copy["tabs"].is_object(), tables);
    copy
}

#[track_caller]
fn started_from(copies: &[&Value], opened: &str, options: LoadOptions) -> BrowserState {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    for (at, copy) in copies.iter().enumerate() {
        let name = format!("{DAILY_BACKUP}{}.json", at + 1);
        put_backup(&dir, &name, NOW - (copies.len() - at) as i64, copy);
    }
    let loaded = load(&dir, options, NOW, |data| BrowserState::hydrate(data, NOW));
    let source = loaded.report.source;
    assert!(
        matches!(&source, SessionSource::Backup { name, .. } if name == opened),
        "{source:?} opened, not {opened}; {} lost, newest copy: {}",
        loaded.report.dropped_rows,
        copies[copies.len() - 1]
    );
    assert!(loaded.value.closed.tabs.is_empty());
    loaded.value
}

fn open_pages(state: &BrowserState) -> Vec<&str> {
    let mut pages: Vec<&str> = state.tabs.values().map(|tab| tab.url.as_str()).collect();
    pages.sort_unstable();
    pages
}

#[test]
fn a_copy_made_after_the_last_window_closed_brings_only_that_window_back() {
    let older = whole(&[&page("older")]);
    let closed = with_its_last_window_closed(&two_tabs());
    for tables in [false, true] {
        let copy = copy_in_form(&closed, tables);
        let options = LoadOptions::default();
        let started = started_from(&[&older, &copy], "session-backup-2.json", options);
        assert_eq!(started.closed.windows.len(), 1, "tables {tables}");
        let started = after(started, vec![Action::OpenLastWindowOrNew]);
        assert_eq!(open_pages(&started), [page("kept")], "tables {tables}");
        assert!(started.closed.windows.is_empty(), "tables {tables}");
    }
}

#[test]
fn the_window_closed_last_stays_out_once_another_one_is_open() {
    let closed = with_its_last_window_closed(&two_tabs());
    let copied = after(closed, vec![open_a_window_with("another")]);
    assert!(copied.closed.windows.last().unwrap().last_window);
    for tables in [false, true] {
        let copy = copy_in_form(&copied, tables);
        let options = LoadOptions::default();
        let started = started_from(&[&copy], "session-backup-1.json", options);
        assert!(started.closed.windows.is_empty(), "tables {tables}");
        assert_eq!(open_pages(&started), [page("another")], "tables {tables}");
    }
}

#[test]
fn the_window_closed_last_brings_its_pinned_folder_back_with_it() {
    let mut doc = whole(&[&page("kept"), &page("closed-before"), &page("filed")]);
    doc["groups"] = json!([{
        "id": "g1", "name": "Keep", "windowId": "w1", "profileId": "default",
        "tabIds": ["t3"], "pinned": true
    }]);
    let older = whole(&[&page("older")]);
    let copy = copy_in_form(&with_its_last_window_closed(&doc), false);
    let options = LoadOptions::default();
    let started = started_from(&[&older, &copy], "session-backup-2.json", options);
    let started = after(started, vec![Action::OpenLastWindowOrNew]);
    assert_eq!(open_pages(&started), [page("filed"), page("kept")]);
    for tab in started.tabs.values() {
        let filed = started.in_pinned_container(tab.id.as_str());
        assert_eq!(filed, tab.url == page("filed"), "{}", tab.url);
    }
    let names: Vec<&str> = started.groups.values().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Keep"]);
}

#[test]
fn a_last_window_with_only_a_new_tab_counts_as_empty() {
    let mut copy = copy_in_form(&with_its_last_window_closed(&two_tabs()), false);
    copy["closedWindows"][1]["tabs"][0]["url"] = json!("chrome://newtab/");
    let older = whole(&[&page("older")]);
    let options = LoadOptions::default();
    let started = started_from(&[&older, &copy], "session-backup-1.json", options);
    assert_eq!(open_pages(&started), [page("older")]);
}

#[test]
fn a_damaged_closed_window_never_costs_the_copy_its_place() {
    let older = whole(&[&page("older")]);
    let waiting = copy_in_form(&with_its_last_window_closed(&two_tabs()), false);
    let mut pins = whole(&[]);
    pins["windows"] = json!([]);
    pins["windowOrder"] = json!([]);
    pins["parkedPins"]["default"] = json!({
        "tabs": [{"id": "p1", "url": page("pinned"), "title": "", "profileId": "default"}],
        "groups": []
    });
    let open = whole(&[&page("open")]);
    for (mut newer, reopened) in [(waiting, 1), (pins, 0), (open, 0)] {
        for damaged in [false, true] {
            if damaged {
                let row = json!({"id": "cw9", "lastWindow": true, "tabs": [5]});
                newer["closedWindows"].as_array_mut().unwrap().push(row);
            }
            let options = LoadOptions::default();
            let started = started_from(&[&older, &newer], "session-backup-2.json", options);
            assert_eq!(started.closed.windows.len(), reopened, "{newer}");
        }
    }
}

#[test]
fn the_window_closed_last_comes_back_even_if_its_profile_is_gone() {
    let older = whole(&[&page("older")]);
    let waiting = copy_in_form(&with_its_last_window_closed(&two_tabs()), false);
    for (window, tab) in [("gone", "default"), ("default", "gone"), ("gone", "gone")] {
        let mut copy = waiting.clone();
        copy["closedWindows"][1]["window"]["profileId"] = json!(window);
        copy["closedWindows"][1]["tabs"][0]["profileId"] = json!(tab);
        let options = LoadOptions::default();
        let started = started_from(&[&older, &copy], "session-backup-2.json", options);
        let started = after(started, vec![Action::OpenLastWindowOrNew]);
        assert_eq!(open_pages(&started), [page("kept")], "{window}, {tab}");
        let mut owners = started.tabs.values().map(|tab| tab.profile_id.as_str());
        assert!(owners.all(|owner| owner == "default"), "{window}, {tab}");
    }
}

#[test]
fn starting_fresh_lists_the_last_window_like_an_open_one() {
    let waiting = copy_in_form(&with_its_last_window_closed(&two_tabs()), false);
    let open = whole(&[&page("kept")]);
    for copy in [waiting, open] {
        let fresh = LoadOptions {
            restore_session: Some(false),
            ..LoadOptions::default()
        };
        let started = started_from(&[&copy], "session-backup-1.json", fresh);
        assert!(started.windows.is_empty());
        let closed = &started.closed.windows;
        assert!(closed.iter().all(|w| !w.last_window));
        let tabs = closed.iter().flat_map(|w| &w.tabs);
        let listed: Vec<&str> = tabs.map(|tab| tab.snapshot.url.as_str()).collect();
        assert_eq!(listed, [page("kept")]);
        let started = after(started, vec![Action::OpenLastWindowOrNew]);
        let pages = open_pages(&started);
        assert!(pages.into_iter().all(crate::tabs::is_new_tab_url));
    }
}

#[test]
fn a_copy_opened_for_its_last_window_keeps_a_newer_denial() {
    let mut older = whole(&[&page("older")]);
    let mut waiting = copy_in_form(&with_its_last_window_closed(&two_tabs()), false);
    for copy in [&mut older, &mut waiting] {
        copy["settings"]["cliControl"] = json!(true);
    }
    let mut newer = whole(&[""]);
    newer["settings"]["cliControl"] = json!(false);
    newer["settingsMeta"] = json!({
        "chosen": ["cliControl"], "chosenAt": {"cliControl": 3}, "choiceRevisions": {"cliControl": 2}
    });
    let options = LoadOptions::default();
    let copies = [&older, &waiting, &newer];
    let started = started_from(&copies, "session-backup-2.json", options);
    assert!(!started.settings.cli_control);
    assert_eq!(started.settings_meta.choice_revision("cliControl"), 2);
    let started = after(started, vec![Action::OpenLastWindowOrNew]);
    assert_eq!(open_pages(&started), [page("kept")]);
}

#[test]
fn a_pinned_folder_of_new_tabs_beats_an_older_page_open_or_parked() {
    let mut open = whole(&["chrome://newtab/"]);
    open["groups"] = json!([{
        "id": "g1", "name": "Keep", "windowId": "w1", "profileId": "default",
        "tabIds": ["t1"], "pinned": true
    }]);
    let mut parked = whole(&[]);
    parked["windows"] = json!([]);
    parked["windowOrder"] = json!([]);
    parked["parkedPins"]["default"] = json!({
        "tabs": [{"id": "t1", "profileId": "default", "groupId": "g1", "url": "", "title": ""}],
        "groups": [{"id": "g1", "name": "Keep"}]
    });
    for (newer, closed) in [(open, false), (parked, true)] {
        let folder = tempfile::tempdir().unwrap();
        let dir = DataDir::new(folder.path());
        put(&dir, "session-backup-1.json", copy_of("older", Whole, 3));
        put_backup(&dir, "session-backup-2.json", NOW - 1, &newer);
        let loaded = load(&dir, LoadOptions::default(), NOW, |data| {
            BrowserState::hydrate(data, NOW)
        });
        assert!(
            matches!(&loaded.report.source, SessionSource::Backup { name, .. } if name == "session-backup-2.json"),
            "{:?}: {newer}",
            loaded.report
        );
        if closed {
            let pins = &loaded.value.persisted.parked_pins["default"];
            assert_eq!(pins.groups[0].name, "Keep");
            assert_eq!(pins.tabs[0].group_id.as_deref(), Some("g1"));
        } else {
            assert!(loaded.value.in_pinned_container("t1"));
            assert_eq!(loaded.value.groups["g1"].name, "Keep");
        }
    }
}

#[test]
fn a_copy_with_only_pins_counts_as_one_with_pages() {
    let mut parked = whole(&[]);
    parked["windows"] = json!([]);
    parked["parkedPins"] = json!({"default": {
        "tabs": [{"id": "p1", "url": page("pinned"), "title": "", "profileId": "default"}],
        "groups": []
    }});
    let mut pinned = whole(&[""]);
    pinned["tabs"][0]["pin"] = json!({"as": "row"});
    for only_pins in [parked, pinned] {
        let folder = tempfile::tempdir().unwrap();
        let dir = DataDir::new(folder.path());
        put(&dir, "session-backup-1.json", copy_of("older", Whole, 3));
        put_backup(&dir, "session-backup-2.json", NOW - 1, &only_pins);
        let (_, report, _) = load_plain(&dir);
        assert!(
            matches!(&report.source, SessionSource::Backup { name, .. } if name == "session-backup-2.json"),
            "{:?}",
            report.source
        );
    }
}

#[test]
fn a_missing_session_passes_over_a_damaged_newest_copy() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    put(&dir, "session-backup-1.json", copy_of("kept", Whole, 4));
    put(&dir, "session-backup-2.json", copy_of("in-part", InPart, 3));
    put(
        &dir,
        "session-backup-3.json",
        copy_of("damaged", Damaged, 2),
    );
    let (data, report, _) = load_plain(&dir);
    assert_eq!(data.tabs[&TabId::new("t1")].url, page("kept"));
    let name = "session-backup-1.json".to_owned();
    assert_eq!(report.source, SessionSource::Backup { name, age_days: 4 });
    assert_eq!(report.dropped_rows, 0);
}

#[test]
fn a_session_opened_from_a_copy_lists_nothing_as_closed() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    let mut doc: Value =
        serde_json::from_str(include_str!("../../../../tests/fixtures/session-v12.json")).unwrap();
    let group =
        json!([{"id": "cg1", "group": {"id": "g1", "name": "Closed"}, "tabs": [], "closedAt": 3}]);
    doc["closedGroups"] = group.clone();
    doc["deletedGroups"] = group;
    let listed = |data: &SessionData| {
        let closed = &data.closed;
        [
            closed.tabs.len(),
            closed.windows.len(),
            closed.groups.len(),
            closed.deleted_groups.len(),
            closed.cleaned_tabs.len(),
        ]
    };
    put_backup(&dir, "session-backup-1.json", NOW - 1, &doc);
    let (data, _, _) = load_plain(&dir);
    assert_eq!(listed(&data), [0; 5]);
    assert!(!data.tabs.is_empty());

    put(&dir, SESSION, Some("{ cut".to_owned()));
    let (data, _, _) = load_plain(&dir);
    assert!(listed(&data).iter().all(|rows| *rows > 0));
}

#[test]
fn good_copies_outlast_eight_days_of_missing_sessions() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    for day in 1..=DAILY_BACKUPS_KEPT {
        let name = format!("{DAILY_BACKUP}{day}.json");
        let age = (DAILY_BACKUPS_KEPT - day + 1) as i64;
        put(&dir, &name, copy_of("kept", Whole, age));
    }
    for day in 0..=8 {
        let now = NOW + day * BACKUP_EVERY_MS;
        if dir.exists(SESSION) {
            dir.remove(SESSION).unwrap();
        }
        let mut loaded = load(&dir, LoadOptions::default(), now, |data| {
            BrowserState::hydrate(data, now)
        });
        assert!(matches!(loaded.report.source, SessionSource::Backup { .. }));
        loaded
            .files
            .save(&loaded.value.session_json(), now)
            .unwrap();
        let copies = backups(&dir, &[DAILY_BACKUP], now);
        if day == 0 {
            assert_eq!(copies.len(), DAILY_BACKUPS_KEPT + 1, "none goes at first");
        }
        assert!(copies.len() >= DAILY_BACKUPS_KEPT, "day {day}");
        for copy in copies {
            let tabs = copy.doc["tabs"].as_array().unwrap();
            assert_eq!(tabs.len(), 1, "day {day}: {}", copy.name);
            assert_eq!(tabs[0]["url"], page("kept"), "day {day}: {}", copy.name);
        }
    }
}

#[test]
fn a_copy_still_opens_fresh_windows_by_choice() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    let mut doc = whole(&[&page("kept")]);
    doc["settings"]["restoreSession"] = json!(false);
    put_backup(&dir, "session-backup-1.json", NOW - 1, &doc);
    let loaded = load(&dir, LoadOptions::default(), NOW, |data| {
        BrowserState::hydrate(data, NOW)
    });
    assert!(matches!(loaded.report.source, SessionSource::Backup { .. }));
    assert!(!loaded.value.settings.restore_session);
    assert!(loaded.value.windows.is_empty());
}
