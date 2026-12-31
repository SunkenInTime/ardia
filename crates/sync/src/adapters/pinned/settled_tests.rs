use std::sync::Arc;

use serde_json::json;
use state::actions::{Action, NewTab};
use state::model::TabPin;
use state::persistence::session::{LoadOptions, SessionData};
use state::sync::ProfileLink;
use state::sync_engine::scope::SyncRecord;
use state::windows::WindowKind;
use state::{BrowserState, TabId};

use super::super::open_tabs::{NOTHING_MISSING, OPEN_TAB};
use super::super::{main_windows, tab_mut};
use super::*;
use crate::adapters::data_engine::fake;
use crate::adapters::{CycleView, PROFILE_OPEN_TABS};
use crate::host::SyncHost;
use crate::main_handshake_tests::current_thread;

const NOW: i64 = 1_795_624_452_665;

struct Here {
    cx: CycleContext,
    scope: ScopeState,
    now: i64,
}

impl Here {
    fn new() -> Here {
        let mut state = BrowserState::from_session(SessionData::fresh(LoadOptions::default()), NOW);
        let profile = ProfileId::default_profile();
        let shared = Arc::make_mut(&mut state.profiles)
            .get_mut(&profile)
            .unwrap();
        Arc::make_mut(shared).sync_tabs = true;
        let (mut cx, _) = fake::context(state, "here");
        cx.view = CycleView::captured(&cx.host);
        {
            let mut doc = cx.doc.lock();
            doc.types.insert("tabs".into(), true);
            let link = ProfileLink {
                sync_id: "shared".into(),
                enabled: true,
                extra: Default::default(),
            };
            doc.profiles.insert(profile.to_string(), link);
        }
        Here {
            cx,
            scope: ScopeState::default(),
            now: NOW,
        }
    }

    fn inputs(&self, prefix: &str) -> Option<String> {
        let extract = ExtractContext::new(&self.scope, self.now);
        settles_from(&self.cx, &ProfileId::default_profile(), prefix, &extract)
    }

    fn edit(&self, edit: impl Fn(&mut BrowserState)) {
        self.cx.host.update_state(|s| {
            let mut next = s.clone();
            edit(&mut next);
            (Some(next), ())
        });
    }

    fn wait_for_a_move(&self, until: i64) {
        self.edit(|s| {
            let profile = ProfileId::default_profile();
            let tab = json!({ "id": "1", "url": "https://a.example/", "profileId": profile });
            let pins = json!({ "tabs": [tab], "groups": [] });
            let waits = json!({ "1": { "g": "folder", "w": until } });
            let kept = Arc::make_mut(&mut s.persisted);
            kept.pin_sync.insert(profile.to_string(), waits);
            let pins = serde_json::from_value(pins).unwrap();
            kept.parked_pins.insert(profile, pins);
        });
        self.cx.view.refresh();
    }
}

#[test]
fn every_input_of_a_pin_or_an_open_tab_is_noticed() {
    type Change = fn(&mut Here);
    let changes: [(&str, Change); 7] = [
        ("the browser", |here| {
            here.edit(|_| {});
            here.cx.view.refresh();
        }),
        ("sync's memory", |here| {
            here.cx.memory.lock().update("x", |n: &mut u64| *n += 1);
        }),
        ("sync turned off and on", |here| {
            here.cx.memory.lock().clear();
        }),
        ("the open-tab setting", |here| {
            here.cx.doc.lock().types.insert("tabs".into(), false);
        }),
        ("open tabs taken back", |here| {
            here.edit(|s| {
                let profiles = Arc::make_mut(&mut s.profiles);
                let shared = profiles.get_mut(&ProfileId::default_profile()).unwrap();
                Arc::make_mut(shared).sync_tabs = false;
            });
            here.cx.view.refresh();
            let profile = ProfileId::default_profile();
            here.cx
                .set_link_extra(&profile, "tabsRetire", Some(json!(true)));
        }),
        ("another device's switch", |here| {
            let record = SyncRecord {
                h: "stamp".into(),
                v: json!({ "on": false }),
                o: ("there".into(), 1),
            };
            let flags = [(format!("{PROFILE_OPEN_TABS}shared"), record)];
            here.cx.app_records = Arc::new(flags.into_iter().collect());
        }),
        ("a folded group", |here| {
            let folds = json!({ "pinn:g:1": "2" });
            here.scope.other.insert(FOLDED_GROUPS.into(), folds);
        }),
    ];
    for prefix in [PIN_TAB, OPEN_TAB] {
        for (what, change) in changes {
            let mut here = Here::new();
            let before = here.inputs(prefix);
            assert!(before.is_some() && before == here.inputs(prefix));
            change(&mut here);
            let after = here.inputs(prefix);
            assert!(after.is_some() && after != before, "{what}, {prefix}");
        }
    }
}

#[test]
fn nothing_settles_until_what_waits_outside_the_records_is_done() {
    type Change = fn(&mut Here);
    let waits: [(&str, Change, Change); 2] = [
        (
            "a closed tab isn't sent",
            |here| {
                let closes = json!({ "p:shared": ["1"] });
                here.cx.doc.lock().extra.insert("tabCloses".into(), closes);
            },
            |here| {
                let profile = ProfileId::default_profile();
                open_tabs::settle_closes(&here.cx, &profile, &["1".into()]);
            },
        ),
        (
            "the cycle sees an older browser",
            |here| here.edit(|_| {}),
            |here| drop(here.cx.view.refresh()),
        ),
    ];
    for prefix in [PIN_TAB, OPEN_TAB] {
        for (what, wait, end) in waits {
            let mut here = Here::new();
            assert!(here.inputs(prefix).is_some());
            wait(&mut here);
            assert_eq!(here.inputs(prefix), None, "{what}, {prefix}");
            end(&mut here);
            assert!(here.inputs(prefix).is_some(), "after {what}, {prefix}");
        }
    }
}

#[test]
fn a_pin_settles_only_after_its_move_stops_waiting() {
    let mut here = Here::new();
    here.wait_for_a_move(NOW + 1);
    assert_eq!(here.inputs(PIN_TAB), None);
    assert!(here.inputs(OPEN_TAB).is_some());
    here.now += 1;
    assert!(here.inputs(PIN_TAB).is_some());
    here.now -= 1;
    assert_eq!(here.inputs(PIN_TAB), None, "the clock went back");
}

#[test]
fn a_tab_that_became_a_pin_again_is_noticed() {
    let here = Here::new();
    let profile = ProfileId::default_profile();
    let act = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(profile.clone()),
        url: Some("https://a.example/".into()),
        frame: None,
    };
    here.cx.host.store().dispatch(act).unwrap();
    here.cx.view.refresh();
    let before = (*here.cx.host.state()).clone();
    let mut after = before.clone();
    let id = main_windows(&before)[0].tab_ids[0].clone();
    tab_mut(&mut after, id.as_str()).unwrap().pin = Some(TabPin::Row);
    let had = here.inputs(PIN_TAB);
    let note = |wrote| told_pages::forget_pages_sync_wrote(&here.cx, &profile, PIN_TAB, wrote);
    note(Some((before.clone(), before.clone())));
    assert_eq!(here.inputs(PIN_TAB), had, "no tab became a pin");
    note(Some((before, after)));
    assert!(had.is_some() && here.inputs(PIN_TAB) != had);
}

fn cleaned_up_here_but_not_elsewhere() -> (Here, String) {
    let mut here = Here::new();
    let act = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(ProfileId::default_profile()),
        url: Some("https://a.example/".into()),
        frame: None,
    };
    here.cx.host.store().dispatch(act).unwrap();
    let tab = here.open("https://b.example/");
    let record = SyncRecord {
        h: "stamp".into(),
        v: json!({ "u": "https://b.example/", "t": "B", "pos": "V", "a": 0 }),
        o: ("there".into(), 1),
    };
    here.scope.put_record(&format!("{OPEN_TAB}{tab}"), record);
    let tabs = vec![tab.clone()];
    let act = Action::CleanUpTabs { tabs };
    here.cx.host.store().dispatch(act).unwrap();
    (here, tab.to_string())
}

impl Here {
    fn open(&self, url: &str) -> TabId {
        let window = main_windows(&self.cx.host.state())[0].id.clone();
        let tab = NewTab {
            url: Some(url.into()),
            background: true,
            ..NewTab::default()
        };
        let act = Action::NewTab { window, tab };
        self.cx.host.store().dispatch(act).unwrap();
        let window = main_windows(&self.cx.host.state())[0].clone();
        window.tab_ids.last().unwrap().clone()
    }

    fn finds_nothing_missing(&mut self) -> bool {
        let profile = ProfileId::default_profile();
        self.cx.view.refresh();
        open_tabs::prepare(&self.cx, &profile, &mut self.scope);
        let from = read_from(&self.cx, &profile, &self.scope);
        let inputs = from.map(|from| self.scope.inputs(from));
        self.scope.is_settled(NOTHING_MISSING, &inputs)
    }
}

#[test]
fn a_tab_that_only_others_still_have_after_clean_up_settles_until_the_clean_up_is_undone() {
    let (mut here, _) = cleaned_up_here_but_not_elsewhere();
    assert!(here.finds_nothing_missing());
    assert!(here.scope.unapplied.is_empty());
    here.edit(|s| Arc::make_mut(&mut s.closed).cleaned_tabs = Default::default());
    assert!(!here.finds_nothing_missing());
    assert_eq!(here.scope.unapplied.len(), 1, "the tab comes back");
}

#[test]
fn a_tab_that_could_not_take_its_shared_key_tries_again_without_another_edit() {
    let (mut here, shared) = cleaned_up_here_but_not_elsewhere();
    let tab = here.open("https://b.example/");
    let store = here.cx.host.store().clone();
    let main = current_thread(store.clone());
    let answering = here.cx.host.clone();
    here.cx.host = SyncHost::new(store, Some(Arc::downgrade(&main)), Arc::new(true.into()));
    let key = |here: &Here| here.cx.host.state().tabs[&tab].pin_key().to_owned();
    assert!(!here.finds_nothing_missing(), "the app didn't answer");
    assert_ne!(key(&here), shared);
    here.cx.host = answering;
    here.finds_nothing_missing();
    assert_eq!(key(&here), shared);
}
