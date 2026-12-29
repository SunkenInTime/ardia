use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use engine::BrowserEngine;
use parking_lot::Mutex;
use serde_json::{Value, json};
use state::TabId;
use state::tabs::{PermissionKind, SitePrompt};
use ui::site::SiteAnswer;
use ui::site::model::SettingValue;

use super::{
    Broken, Invariant, Lab, LabOptions, Scenario, Step, assert_holds, expect_only, explore,
    release, set_webkit_page_url,
};

fn origin_of(url: &str) -> Option<String> {
    crate::webkit::site_settings::origin_of(url.trim_end_matches('/')).or_else(|| {
        url::Url::parse(url)
            .ok()
            .map(|u| u.origin().ascii_serialization())
    })
}

pub(super) struct SitePanelRun {
    tab: TabId,
    a: String,
    b: String,
    engine_values: Arc<Mutex<HashMap<String, String>>>,
    user_set_on: RefCell<Option<String>>,
}

fn site_panel_start() -> (Lab, SitePanelRun) {
    let lab = Lab::new(LabOptions::default());
    let a = lab.origin("panel-a");
    let b = lab.origin("panel-b");
    let tab = lab.open(&format!("{a}/"));
    let engine_values = Arc::new(Mutex::new(HashMap::from([
        (a.clone(), "block".to_owned()),
        (b.clone(), "allow".to_owned()),
    ])));
    let read = engine_values.clone();
    lab.engine
        .set_service_handler("ac_site_settings_get", move |_, args| {
            let origin = args["origin"].as_str().unwrap_or_default();
            let value = read
                .lock()
                .get(origin)
                .cloned()
                .unwrap_or_else(|| "ask".into());
            Ok(json!({ "javascript": { "value": value, "isDefault": false } }))
        });
    let write = engine_values.clone();
    lab.engine
        .set_service_handler("ac_site_settings_set", move |_, args| {
            if args["type"] == "javascript" {
                let origin = args["origin"].as_str().unwrap_or_default().to_owned();
                let value = args["value"].as_str().unwrap_or_default().to_owned();
                write.lock().insert(origin, value);
            }
            Ok(json!({ "ok": true }))
        });
    lab.engine
        .gate()
        .hold_services(&["ac_site_settings_get", "ac_site_settings_set"]);
    lab.app.refresh_site_panel_for(tab.clone());
    lab.settle();
    (
        lab,
        SitePanelRun {
            tab,
            a,
            b,
            engine_values,
            user_set_on: RefCell::new(None),
        },
    )
}

fn site_panel_check(lab: &Lab, run: &SitePanelRun, at_end: bool) -> Vec<Broken> {
    let mut broken = Vec::new();
    let Some(url) = lab.url_of(&run.tab) else {
        return broken;
    };
    let here = origin_of(&url).unwrap_or_default();
    let shown = lab
        .app
        .site_panel_for(&run.tab)
        .settings
        .and_then(|s| s.get("javascript"))
        .map(|s| s.value);
    if here == run.b && shown == Some(SettingValue::Block) {
        broken.push(Broken::new(
            Invariant::ReplyStaysWithItsOrigin,
            format!("the panel on {here} shows {}'s JavaScript block", run.a),
        ));
    }
    if at_end
        && let Some(set_on) = run.user_set_on.borrow().as_ref()
        && *set_on == here
    {
        let engine = run.engine_values.lock().get(&here).cloned();
        let want = engine.as_deref().map(SettingValue::parse);
        if shown != want {
            broken.push(Broken::new(
                Invariant::UserSettingKept,
                format!("the user's JavaScript choice on {here} is {want:?} in the engine but the panel shows {shown:?}"),
            ));
        }
    }
    broken
}

fn site_panel() -> Scenario<SitePanelRun> {
    Scenario {
        name: "site.rs site settings replies",
        start: site_panel_start,
        injections: vec![
            ("navigate to page b", |lab, run| {
                lab.navigate(&run.tab, &format!("{}/", run.b))
            }),
            ("close the tab", |lab, run| lab.close(&run.tab)),
            ("user allows JavaScript here", |lab, run| {
                let here = lab
                    .url_of(&run.tab)
                    .and_then(|u| origin_of(&u))
                    .unwrap_or_default();
                *run.user_set_on.borrow_mut() = Some(here);
                lab.app.site_answer_for(
                    run.tab.clone(),
                    SiteAnswer::SetPermission {
                        kind: "javascript".into(),
                        value: SettingValue::Allow,
                    },
                );
            }),
            ("reopen the site panel", |lab, run| {
                lab.app.refresh_site_panel_for(run.tab.clone())
            }),
        ],
        max_injections: 2,
        cancels: false,
        check: site_panel_check,
    }
}

#[test]
fn class1_site_settings_replies() {
    let report = explore(&site_panel());
    expect_only(&report, &[]);
}

#[test]
fn class1_site_panel_keeps_the_left_pages_settings() {
    assert_holds(
        &site_panel(),
        &[
            Step::Inject("user allows JavaScript here"),
            release("#1 ac_site_settings_get"),
            Step::Inject("navigate to page b"),
        ],
        Invariant::ReplyStaysWithItsOrigin,
    );
}

pub(super) struct FindRun {
    tab: TabId,
    a: String,
    answer: RefCell<Option<futures::channel::oneshot::Receiver<Option<String>>>>,
    delivered: RefCell<Option<(Option<String>, Option<String>)>>,
}

fn find_start() -> (Lab, FindRun) {
    let lab = Lab::new(LabOptions::default());
    let a = format!("{}/", lab.origin("find-a"));
    let tab = lab.open(&a);
    let engine = Arc::downgrade(&lab.engine);
    lab.engine.set_evaluator(move |tab, _| {
        let url = engine
            .upgrade()
            .and_then(|e| e.tab_info(tab).ok())
            .map(|info| info.url)
            .unwrap_or_default();
        Ok(Some(json!(format!("selected on {url}"))))
    });
    lab.engine
        .gate()
        .hold(|kind| matches!(kind, engine::mock_gate::HeldKind::Evaluate { .. }));
    let answer = lab.app.selection_for_find_of(tab.clone());
    lab.settle();
    (
        lab,
        FindRun {
            tab,
            a,
            answer: RefCell::new(Some(answer)),
            delivered: RefCell::new(None),
        },
    )
}

fn find_check(lab: &Lab, run: &FindRun, _: bool) -> Vec<Broken> {
    let got = run
        .answer
        .borrow_mut()
        .as_mut()
        .and_then(|answer| answer.try_recv().ok().flatten());
    if let Some(text) = got {
        run.answer.borrow_mut().take();
        *run.delivered.borrow_mut() = Some((text, lab.url_of(&run.tab)));
    }
    let mut broken = Vec::new();
    if let Some((Some(text), Some(url))) = run.delivered.borrow().as_ref()
        && *text == format!("selected on {}", run.a)
        && *url != run.a
    {
        broken.push(Broken::new(
            Invariant::ReplyStaysWithItsOrigin,
            format!("Use Selection for Find hands {text:?} to the tab now on {url}"),
        ));
    }
    broken
}

fn find_selection() -> Scenario<FindRun> {
    Scenario {
        name: "site.rs Use Selection for Find",
        start: find_start,
        injections: vec![
            ("navigate to page b", |lab, run| {
                lab.navigate(&run.tab, &format!("{}/", lab.origin("find-b")))
            }),
            ("close the tab", |lab, run| lab.close(&run.tab)),
            ("switch to another tab", |lab, _| {
                let other = lab.open("https://elsewhere.race.example/");
                lab.activate(&other);
            }),
        ],
        max_injections: 1,
        cancels: false,
        check: find_check,
    }
}

#[test]
fn class1_find_selection_reply() {
    let report = explore(&find_selection());
    expect_only(&report, &[Invariant::ReplyStaysWithItsOrigin]);
}

#[test]
fn class1_find_selection_after_navigation() {
    assert_holds(
        &find_selection(),
        &[Step::Inject("navigate to page b"), release("#1")],
        Invariant::ReplyStaysWithItsOrigin,
    );
}

type Seen = Arc<Mutex<HashMap<String, (u64, u64)>>>;

pub(super) struct TargetsRun {
    tabs: Vec<TabId>,
    homes: Arc<Mutex<HashMap<String, Vec<u64>>>>,
    seen: Seen,
    broken: Arc<Mutex<Vec<Broken>>>,
}

fn parse_target(target: &str) -> Option<(u64, u64)> {
    let mut parts = target.strip_prefix("TARGET-")?.split('-');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

fn read_windows_into(lab: &Lab, run: &TargetsRun) {
    let homes = run.homes.clone();
    let seen = run.seen.clone();
    let broken = run.broken.clone();
    lab.app.read_windows(&json!({}), move |answer| {
        let windows = answer.unwrap_or(Value::Null);
        let tabs = windows
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|w| w["tabs"].as_array().cloned().unwrap_or_default());
        for tab in tabs {
            let Some((engine, page)) = tab["targetId"].as_str().and_then(parse_target) else {
                continue;
            };
            let id = tab["id"].as_str().unwrap_or_default().to_owned();
            let own = homes.lock().get(&id).is_some_and(|h| h.contains(&engine));
            if !own {
                broken.lock().push(Broken::new(
                    Invariant::ReplyStaysWithItsOrigin,
                    format!("windows lists {id} with engine tab {engine}'s target, which was never its page"),
                ));
            }
            let mut seen = seen.lock();
            if let Some((last_engine, last_page)) = seen.get(&id)
                && *last_engine == engine
                && *last_page > page
            {
                broken.lock().push(Broken::new(
                    Invariant::ReplyStaysWithItsOrigin,
                    format!("windows lists {id} with an older target after a newer one was listed"),
                ));
            }
            seen.insert(id, (engine, page));
        }
    });
}

fn note_homes(lab: &Lab, run: &TargetsRun) {
    let state = lab.state();
    let mut homes = run.homes.lock();
    for id in state.tabs.keys() {
        if let Some(engine) = lab.app.engine_tab(id) {
            let entry = homes.entry(id.as_str().to_owned()).or_default();
            if !entry.contains(&engine.get()) {
                entry.push(engine.get());
            }
        }
    }
}

fn targets_start() -> (Lab, TargetsRun) {
    let lab = Lab::new(LabOptions::default());
    let tabs = vec![
        lab.open(&format!("{}/", lab.origin("cdp-a"))),
        lab.open(&format!("{}/", lab.origin("cdp-b"))),
    ];
    lab.engine.gate().hold(|kind| {
        matches!(kind, engine::mock_gate::HeldKind::DevTools { method, .. } if method == "Target.getTargetInfo")
    });
    let run = TargetsRun {
        tabs,
        homes: Arc::new(Mutex::new(HashMap::new())),
        seen: Arc::new(Mutex::new(HashMap::new())),
        broken: Arc::new(Mutex::new(Vec::new())),
    };
    note_homes(&lab, &run);
    read_windows_into(&lab, &run);
    lab.settle();
    (lab, run)
}

fn targets_check(_: &Lab, run: &TargetsRun, _: bool) -> Vec<Broken> {
    std::mem::take(&mut *run.broken.lock())
}

fn devtools_targets() -> Scenario<TargetsRun> {
    Scenario {
        name: "control_targets.rs DevTools targets",
        start: targets_start,
        injections: vec![
            ("renderer swap in the first tab", |lab, run| {
                if let Some(live) = lab.app.engine_tab(&run.tabs[0]) {
                    lab.engine.replace_target(live);
                }
            }),
            ("close the first tab", |lab, run| lab.close(&run.tabs[0])),
            ("list windows again", |lab, run| {
                note_homes(lab, run);
                read_windows_into(lab, run)
            }),
        ],
        max_injections: 2,
        cancels: false,
        check: targets_check,
    }
}

#[test]
fn class1_devtools_targets() {
    let report = explore(&devtools_targets());
    expect_only(&report, &[]);
}

fn listed_target(lab: &Lab, tab: &TabId, retire: impl FnOnce(&Lab, engine::EngineTabId)) -> Value {
    let live = lab.app.engine_tab(tab).expect("a live tab");
    lab.engine.gate().hold(|kind| {
        matches!(kind, engine::mock_gate::HeldKind::DevTools { method, .. } if method == "Target.getTargetInfo")
    });
    let answered: Arc<Mutex<Option<Value>>> = Arc::default();
    let into = answered.clone();
    lab.app.read_windows(&json!({}), move |answer| {
        *into.lock() = answer.ok();
    });
    lab.settle();
    assert!(
        lab.held_replies().iter().any(|held| matches!(
            &held.kind,
            engine::mock_gate::HeldKind::DevTools { tab: t, .. } if *t == live
        )),
        "the lookup is in flight"
    );
    retire(lab, live);
    lab.settle();
    lab.engine.gate().stop_holding();
    lab.engine.gate().release_all();
    lab.settle_until("windows answers", |_| answered.lock().is_some());
    let windows = answered.lock().clone().expect("windows");
    windows
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|w| w["tabs"].as_array().cloned().unwrap_or_default())
        .find(|t| t["id"] == json!(tab.as_str()))
        .map(|t| t["targetId"].clone())
        .unwrap_or(Value::Null)
}

#[test]
fn class1_devtools_target_retired_during_lookup() {
    let lab = Lab::new(LabOptions::default());
    let tab = lab.open(&format!("{}/", lab.origin("cdp-retired")));
    let replaced = listed_target(&lab, &tab, |lab, live| {
        lab.engine.set_awaiting_first_document(live, true);
    });
    assert_eq!(
        replaced,
        Value::Null,
        "a page replaced while its lookup was in flight has no target yet"
    );
    lab.engine
        .set_awaiting_first_document(lab.app.engine_tab(&tab).expect("live"), false);
    let other = lab.open(&format!("{}/", lab.origin("cdp-closed")));
    let closed = listed_target(&lab, &other, |lab, live| {
        let _ = lab.engine.close_now(live);
    });
    assert_eq!(
        closed,
        Value::Null,
        "a page closed mid-lookup lists no target"
    );
}

type Decision = Rc<Cell<Option<bool>>>;

pub(super) struct WebKitAskRun {
    tab: TabId,
    profile: String,
    a: String,
    asks: Vec<(String, Decision)>,
}

fn webkit_leave(lab: &Lab, run: &WebKitAskRun, closing: bool) {
    let mut ids = crate::webkit::permissions::drop_tab(&run.tab);
    ids.extend(crate::webkit::notifications::forget_asks(&run.tab));
    let tab = run.tab.clone();
    lab.app.post(move |c| c.webkit_capture_dropped(&tab, ids));
    if closing {
        set_webkit_page_url(&run.tab, None);
        lab.close(&run.tab);
    } else {
        let b = format!("{}/", lab.origin("wk-b"));
        set_webkit_page_url(&run.tab, Some(&b));
        lab.navigate(&run.tab, &b);
    }
}

fn webkit_ask_start(notifications: bool) -> (Lab, WebKitAskRun) {
    let lab = Lab::new(LabOptions::default());
    let a = lab.origin("wk-a");
    let tab = lab.open(&format!("{a}/"));
    set_webkit_page_url(&tab, Some(&format!("{a}/")));
    let state = lab.state();
    let profile = state.engine_profile(&state.tab(tab.as_str()).expect("tab").profile_id);
    lab.engine
        .set_service_handler("ac_site_settings_get", |_, _| Ok(json!({})));
    lab.engine.gate().hold_services(&["ac_site_settings_get"]);
    lab.app.install_webkit_notifications();
    let mut run = WebKitAskRun {
        tab,
        profile,
        a,
        asks: Vec::new(),
    };
    ask(&lab, &mut run, notifications);
    lab.settle();
    (lab, run)
}

fn ask(lab: &Lab, run: &mut WebKitAskRun, notifications: bool) {
    let Some(here) = crate::webkit::services::page_url(&run.tab).and_then(|u| origin_of(&u)) else {
        return;
    };
    let decision: Decision = Rc::new(Cell::new(None));
    run.asks.push((here.clone(), decision.clone()));
    if notifications {
        let message = crate::webkit::services::PageMessage {
            kind: "notification".into(),
            data: json!({ "type": "request", "id": format!("n{}", run.asks.len()) }),
            frame: String::new(),
            main_frame: true,
            origin: Some(here),
            autofill: false,
            page_url: None,
        };
        lab.app.install_webkit_notifications();
        lab.app.webkit_notification(&run.tab, &message);
        return;
    }
    lab.app.install_webkit_notifications();
    crate::webkit::permissions::request(
        &run.tab,
        &run.profile,
        &here,
        vec!["camera".into()],
        Box::new(move |allowed| decision.set(Some(allowed))),
    );
}

fn webkit_ask_check(
    lab: &Lab,
    run: &WebKitAskRun,
    at_end: bool,
    kind: PermissionKind,
) -> Vec<Broken> {
    let mut broken = Vec::new();
    let state = lab.state();
    let here = state.tab(run.tab.as_str()).and_then(|t| origin_of(&t.url));
    if let Some(tab) = state.tab(run.tab.as_str()) {
        for prompt in &tab.live.prompts {
            if let SitePrompt::Permission { kind: k, origin } = prompt
                && *k == kind
                && Some(origin) != here.as_ref()
            {
                broken.push(Broken::new(
                    Invariant::NoStalePrompt,
                    format!("{origin}'s {kind:?} prompt shows on {here:?}"),
                ));
            }
        }
    }
    if at_end && kind == PermissionKind::Camera {
        let _ = &run.a;
        for (origin, decision) in &run.asks {
            if Some(origin) != here.as_ref() && decision.get().is_none() {
                broken.push(Broken::new(
                    Invariant::EveryRequestSettled,
                    format!("{origin}'s WebKit decision handler never ran after the page left"),
                ));
            }
        }
    }
    broken
}

fn webkit_permissions() -> Scenario<WebKitAskRun> {
    Scenario {
        name: "webkit/permissions.rs capture lookups",
        start: || webkit_ask_start(false),
        injections: vec![
            ("page leaves for b", |lab, run| {
                webkit_leave(lab, run, false)
            }),
            ("close the tab", |lab, run| webkit_leave(lab, run, true)),
            ("the page asks again", |lab, run| ask(lab, run, false)),
        ],
        max_injections: 2,
        cancels: false,
        check: |lab, run, at_end| webkit_ask_check(lab, run, at_end, PermissionKind::Camera),
    }
}

fn webkit_notifications() -> Scenario<WebKitAskRun> {
    Scenario {
        name: "webkit/notifications.rs permission lookups",
        start: || webkit_ask_start(true),
        injections: vec![
            ("page leaves for b", |lab, run| {
                webkit_leave(lab, run, false)
            }),
            ("close the tab", |lab, run| webkit_leave(lab, run, true)),
            ("the page asks again", |lab, run| ask(lab, run, true)),
        ],
        max_injections: 2,
        cancels: false,
        check: |lab, run, at_end| webkit_ask_check(lab, run, at_end, PermissionKind::Notifications),
    }
}

#[test]
fn class1_webkit_permission_lookups() {
    let report = explore(&webkit_permissions());
    expect_only(&report, &[]);
}

#[test]
fn class1_webkit_notification_lookups() {
    let report = explore(&webkit_notifications());
    expect_only(&report, &[]);
}
