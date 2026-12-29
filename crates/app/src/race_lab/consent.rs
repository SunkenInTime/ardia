use std::cell::RefCell;

use serde_json::json;
use state::actions::Action;
use state::settings::SettingsPatch;
use state::{ProfileId, TabId, WindowId};
use telemetry::Consent;

use super::cold_init::{SyncRun, sync_cold_start};
use super::{
    Broken, Invariant, Lab, LabOptions, Scenario, Step, assert_holds, expect_only, explore, release,
};

fn landed_late(start: &Option<Consent>, fields: &[&str]) -> Vec<Broken> {
    let now = telemetry::consent_now();
    if now.is_none() || now == *start {
        return Vec::new();
    }
    let tally = telemetry::counts::take(now.as_ref());
    fields
        .iter()
        .filter(|field| tally.contains_key(**field))
        .map(|field| {
            Broken::new(
                Invariant::CountStaysInItsConsentEpoch,
                format!(
                    "{field} started in an earlier consent epoch but was counted in the new one"
                ),
            )
        })
        .collect()
}

pub(super) struct SiteCountRun {
    tab: TabId,
    start: Option<Consent>,
}

fn site_count_start() -> (Lab, SiteCountRun) {
    let lab = Lab::new(LabOptions {
        telemetry: true,
        ..LabOptions::default()
    });
    let tab = lab.open(&format!("{}/", lab.origin("count-a")));
    lab.engine
        .set_service_handler("ac_site_settings_get", |_, _| Ok(json!({})));
    lab.engine.gate().hold_services(&["ac_site_settings_get"]);
    let start = telemetry::consent_now();
    assert!(start.is_some(), "the lab shares while it runs");
    lab.app.refresh_site_panel_for(tab.clone());
    lab.settle();
    (lab, SiteCountRun { tab, start })
}

fn consent_injections<C>() -> Vec<super::Inject<C>> {
    vec![
        ("reset the anonymous id", |lab, _| lab.reset_anonymous_id()),
        ("turn sharing off and on", |lab, _| {
            lab.sharing(false);
            lab.sharing(true);
        }),
    ]
}

fn site_count() -> Scenario<SiteCountRun> {
    let mut injections = consent_injections::<SiteCountRun>();
    injections.push(("navigate to page b", |lab, run| {
        lab.navigate(&run.tab, &format!("{}/", lab.origin("count-b")))
    }));
    Scenario {
        name: "site.rs site settings reply counts",
        start: site_count_start,
        injections,
        max_injections: 2,
        cancels: false,
        check: |_, run, at_end| {
            if !at_end {
                return Vec::new();
            }
            landed_late(&run.start, &["site_settings_replies_for_a_left_page"])
        },
    }
}

#[test]
fn class2_site_settings_reply_counts() {
    let report = explore(&site_count());
    expect_only(&report, &[]);
}

#[test]
fn class2_site_settings_left_page_count_after_id_reset() {
    assert_holds(
        &site_count(),
        &[
            Step::Inject("navigate to page b"),
            Step::Inject("reset the anonymous id"),
            release("#1 ac_site_settings_get"),
        ],
        Invariant::CountStaysInItsConsentEpoch,
    );
}

pub(super) struct ControlRun {
    start: Option<Consent>,
    asked_on: RefCell<bool>,
}

fn control_start() -> (Lab, ControlRun) {
    let lab = Lab::new(LabOptions {
        telemetry: true,
        ..LabOptions::default()
    });
    lab.engine.set_service_handler("ac_cli_control", |_, args| {
        Ok(if args["on"] == json!(true) {
            json!({ "state": "off", "connections": 0, "reason": "Address already in use", "generation": 9 })
        } else {
            json!({ "state": "off", "connections": 0, "generation": 10 })
        })
    });
    lab.engine.gate().hold_services(&["ac_cli_control"]);
    let start = telemetry::consent_now();
    let _ = lab.app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("cliControl", true),
        from_sync: false,
    });
    lab.settle();
    (
        lab,
        ControlRun {
            start,
            asked_on: RefCell::new(true),
        },
    )
}

fn program_control_counts() -> Scenario<ControlRun> {
    Scenario {
        name: "program_control.rs failure counts",
        start: control_start,
        injections: consent_injections::<ControlRun>(),
        max_injections: 1,
        cancels: false,
        check: |_, run, at_end| {
            if !at_end || !*run.asked_on.borrow() {
                return Vec::new();
            }
            landed_late(
                &run.start,
                &["cli_control_failures", "cli_control_failure_notes_kept"],
            )
        },
    }
}

#[test]
fn class2_program_control_failure_counts() {
    let report = explore(&program_control_counts());
    expect_only(&report, &[]);
}

pub(super) struct SyncCountRun {
    sync: SyncRun,
    start: Option<Consent>,
}

fn sync_count() -> Scenario<SyncCountRun> {
    Scenario {
        name: "sync_engine ui_bridge cold init counts",
        start: || {
            let (lab, sync) = sync_cold_start(true);
            let start = telemetry::consent_now();
            (lab, SyncCountRun { sync, start })
        },
        injections: consent_injections::<SyncCountRun>(),
        max_injections: 1,
        cancels: false,
        check: |_, run, at_end| {
            let _ = &run.sync;
            if !at_end {
                return Vec::new();
            }
            landed_late(&run.start, &["sync_cold_inits", "sync_cold_init_ms"])
        },
    }
}

#[test]
fn class2_sync_cold_init_counts() {
    let report = explore(&sync_count());
    expect_only(&report, &[]);
}

#[test]
fn class2_sync_cold_init_count_after_id_reset() {
    assert_holds(
        &sync_count(),
        &[
            Step::Inject("reset the anonymous id"),
            release("sync cold init"),
        ],
        Invariant::CountStaysInItsConsentEpoch,
    );
}

#[test]
fn a_pinned_close_confirmed_after_sharing_restarts_counts_in_the_epoch_it_was_asked_in() {
    let lab = Lab::new(LabOptions {
        telemetry: true,
        ..LabOptions::default()
    });
    let home = format!("{}/#/home", lab.origin("pinned"));
    let tab = lab.open(&home);
    let _ = lab.app.dispatch_action(Action::SetPin {
        tab: tab.clone(),
        pin: Some(state::model::TabPin::TILE),
    });
    lab.settle();
    lab.navigate(&tab, &format!("{}/#/settings", lab.origin("pinned")));
    lab.settle();
    let engine_tab = lab.app.engine_tab(&tab).expect("the pin has a page");
    lab.engine
        .set_asks_before_leaving(engine_tab, true)
        .expect("the page can ask");
    let start = telemetry::consent_now();
    lab.close(&tab);
    lab.settle();
    assert_eq!(
        lab.engine.leave_prompts(),
        vec![engine_tab],
        "the page asks first"
    );
    lab.sharing(false);
    lab.sharing(true);
    assert!(lab.engine.answer_leave_prompt(engine_tab, true));
    lab.settle();
    assert_eq!(
        lab.url_of(&tab).as_deref(),
        Some(home.as_str()),
        "the close went through"
    );
    let late = landed_late(&start, &["pinned_closes_back_to_pinned_url"]);
    assert!(late.is_empty(), "{late:?}");
}

#[test]
fn unloading_a_top_app_asks_the_page_before_it_leaves_like_a_close() {
    let lab = Lab::new(LabOptions::default());
    let tab = lab.open(&format!("{}/", lab.origin("unload")));
    let _ = lab.app.dispatch_action(Action::SetPin {
        tab: tab.clone(),
        pin: Some(state::model::TabPin::TILE),
    });
    lab.settle();
    let engine_tab = lab.app.engine_tab(&tab).expect("the pin has a page");
    lab.engine
        .set_asks_before_leaving(engine_tab, true)
        .expect("the page can ask");
    let _ = lab
        .app
        .dispatch_action(Action::UnloadTopApp { tab: tab.clone() });
    lab.settle();
    assert_eq!(
        lab.engine.leave_prompts(),
        vec![engine_tab],
        "the page asks first"
    );
    assert!(lab.engine.answer_leave_prompt(engine_tab, false));
    lab.settle();
    assert!(
        lab.state()
            .tab(tab.as_str())
            .is_some_and(|t| t.page.has_page()),
        "staying keeps the page"
    );
}

fn little_ardia_beside_a_work_profile(lab: &Lab, path: &str) -> (WindowId, ProfileId, TabId) {
    let work = lab
        .app
        .dispatch_action(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        })
        .expect("a profile")
        .profile
        .expect("a profile id");
    let little = lab
        .app
        .dispatch_action(Action::OpenWindow {
            kind: state::windows::WindowKind::LittleArdia,
            profile: None,
            url: Some(format!("{}/{path}", lab.origin("little"))),
            frame: None,
        })
        .expect("a Little Ardia")
        .window
        .expect("its window");
    lab.settle();
    let page = lab
        .state()
        .active_tab(little.as_str())
        .map(|t| t.id.clone())
        .expect("a page");
    (little, work, page)
}

fn switch_profile(lab: &Lab, window: &WindowId, profile: &ProfileId) {
    let _ = lab.app.dispatch_action(Action::SwitchProfile {
        window: window.clone(),
        profile: profile.clone(),
    });
    lab.settle();
}

#[test]
fn switching_little_ardia_to_another_profile_asks_the_page_before_it_leaves() {
    let lab = Lab::new(LabOptions::default());
    let (little, work, page) = little_ardia_beside_a_work_profile(&lab, "form");
    let url = lab.url_of(&page).expect("a url");
    let engine_tab = lab.app.engine_tab(&page).expect("the page is live");
    lab.engine
        .set_asks_before_leaving(engine_tab, true)
        .expect("the page can ask");
    switch_profile(&lab, &little, &work);
    assert_eq!(
        lab.engine.leave_prompts(),
        vec![engine_tab],
        "the page asks first"
    );
    assert!(lab.engine.answer_leave_prompt(engine_tab, false));
    lab.settle();
    let state = lab.state();
    assert_eq!(
        state.windows[&little].tab_ids,
        vec![page.clone()],
        "staying keeps the page"
    );
    assert_ne!(state.windows[&little].profile_id, work);
    assert_eq!(lab.app.engine_tab(&page), Some(engine_tab));
    switch_profile(&lab, &little, &work);
    assert_eq!(lab.engine.leave_prompts(), vec![engine_tab]);
    assert!(lab.engine.answer_leave_prompt(engine_tab, true));
    lab.settle();
    let state = lab.state();
    let shown = state.active_tab(little.as_str()).expect("a page");
    assert_eq!(shown.profile_id, work);
    assert_eq!(shown.url, url);
    assert!(
        state.tab(page.as_str()).is_none(),
        "leaving closes the old page"
    );
}

#[test]
fn a_hidden_little_ardia_page_that_asks_never_changes_which_page_the_switch_reopens() {
    let lab = Lab::new(LabOptions::default());
    let (little, work, page) = little_ardia_beside_a_work_profile(&lab, "shown");
    let url = lab.url_of(&page).expect("a url");
    let form = lab
        .app
        .dispatch_action(Action::NewTab {
            window: little.clone(),
            tab: state::NewTab {
                url: Some(format!("{}/form", lab.origin("little"))),
                ..state::NewTab::default()
            },
        })
        .expect("a second page")
        .tab
        .expect("its id");
    lab.settle();
    lab.activate(&page);
    let engine_tab = lab.app.engine_tab(&form).expect("the form is live");
    lab.engine
        .set_asks_before_leaving(engine_tab, true)
        .expect("the form can ask");
    switch_profile(&lab, &little, &work);
    assert_eq!(lab.engine.leave_prompts(), vec![engine_tab]);
    assert!(lab.engine.answer_leave_prompt(engine_tab, false));
    lab.settle();
    let state = lab.state();
    assert_eq!(
        state.windows[&little].tab_ids.len(),
        2,
        "staying cancels the whole switch"
    );
    assert_ne!(state.windows[&little].profile_id, work);
    assert_eq!(
        state.active_tab(little.as_str()).map(|t| t.id.clone()),
        Some(page),
        "a cancelled switch shows the page it showed before"
    );
    switch_profile(&lab, &little, &work);
    assert_eq!(lab.engine.leave_prompts(), vec![engine_tab]);
    assert!(lab.engine.answer_leave_prompt(engine_tab, true));
    lab.settle();
    let state = lab.state();
    let shown = state.active_tab(little.as_str()).expect("a page");
    assert_eq!(shown.profile_id, work);
    assert_eq!(shown.url, url, "the page that was shown reopens");
    assert_eq!(state.windows[&little].tab_ids, vec![shown.id.clone()]);
}

#[test]
fn a_little_ardia_switch_one_page_refuses_keeps_every_page_it_asked_alive() {
    let lab = Lab::new(LabOptions::default());
    let (little, work, page) = little_ardia_beside_a_work_profile(&lab, "shown");
    let form = lab
        .app
        .dispatch_action(Action::NewTab {
            window: little.clone(),
            tab: state::NewTab {
                url: Some(format!("{}/form", lab.origin("little"))),
                ..state::NewTab::default()
            },
        })
        .expect("a second page")
        .tab
        .expect("its id");
    lab.settle();
    lab.activate(&page);
    let live: Vec<_> = [&page, &form]
        .into_iter()
        .map(|tab| lab.app.engine_tab(tab).expect("live"))
        .collect();
    for engine_tab in &live {
        lab.engine
            .set_asks_before_leaving(*engine_tab, true)
            .expect("it can ask");
    }
    switch_profile(&lab, &little, &work);
    let first = lab.engine.leave_prompts();
    assert_eq!(first.len(), 1, "one page asks at a time");
    assert!(lab.engine.answer_leave_prompt(first[0], true));
    lab.settle();
    let second = lab.engine.leave_prompts();
    assert_eq!(second.len(), 1);
    assert_ne!(second[0], first[0]);
    assert!(lab.engine.answer_leave_prompt(second[0], false));
    lab.settle();
    let state = lab.state();
    assert_ne!(state.windows[&little].profile_id, work);
    assert_eq!(state.windows[&little].tab_ids.len(), 2);
    assert_eq!(
        [&page, &form].map(|tab| lab.app.engine_tab(tab)),
        [Some(live[0]), Some(live[1])],
        "a page that said Leave stays live when another page cancels the switch"
    );
    switch_profile(&lab, &little, &work);
    assert_eq!(
        lab.engine.leave_prompts().len(),
        1,
        "the cancelled switch asks again"
    );
}

#[test]
fn a_little_ardia_switch_whose_profile_went_away_while_asking_keeps_the_page_alive() {
    let lab = Lab::new(LabOptions::default());
    let (little, work, page) = little_ardia_beside_a_work_profile(&lab, "form");
    let engine_tab = lab.app.engine_tab(&page).expect("the page is live");
    lab.engine
        .set_asks_before_leaving(engine_tab, true)
        .expect("the page can ask");
    switch_profile(&lab, &little, &work);
    assert_eq!(lab.engine.leave_prompts(), vec![engine_tab]);
    lab.app
        .dispatch_action(Action::DeleteProfile { profile: work })
        .expect("Work is deleted while the page asks");
    assert!(lab.engine.answer_leave_prompt(engine_tab, true));
    lab.settle();
    let state = lab.state();
    assert_eq!(state.windows[&little].tab_ids, vec![page.clone()]);
    assert_eq!(
        lab.app.engine_tab(&page),
        Some(engine_tab),
        "a switch that can't happen any more leaves the page alive"
    );
}

#[test]
fn a_hidden_little_ardia_page_of_the_target_profile_asks_once_and_the_switch_goes_through() {
    let lab = Lab::new(LabOptions::default());
    let (little, work, page) = little_ardia_beside_a_work_profile(&lab, "shown");
    let url = lab.url_of(&page).expect("a url");
    let form = lab
        .app
        .dispatch_action(Action::NewTab {
            window: little.clone(),
            tab: state::NewTab {
                url: Some(format!("{}/form", lab.origin("little"))),
                profile: Some(work.clone()),
                ..state::NewTab::default()
            },
        })
        .expect("a page of Work")
        .tab
        .expect("its id");
    lab.settle();
    lab.activate(&page);
    let engine_tab = lab.app.engine_tab(&form).expect("the form is live");
    lab.engine
        .set_asks_before_leaving(engine_tab, true)
        .expect("the form can ask");
    switch_profile(&lab, &little, &work);
    assert_eq!(lab.engine.leave_prompts(), vec![engine_tab]);
    assert!(lab.engine.answer_leave_prompt(engine_tab, false));
    lab.settle();
    let state = lab.state();
    assert_ne!(
        state.windows[&little].profile_id, work,
        "staying on a Work page doesn't leave the window in Work"
    );
    assert_eq!(
        state.active_tab(little.as_str()).map(|t| t.id.clone()),
        Some(page)
    );
    switch_profile(&lab, &little, &work);
    assert_eq!(lab.engine.leave_prompts(), vec![engine_tab]);
    assert!(lab.engine.answer_leave_prompt(engine_tab, true));
    lab.settle();
    assert!(lab.engine.leave_prompts().is_empty(), "one Leave is enough");
    let state = lab.state();
    let shown = state.active_tab(little.as_str()).expect("a page");
    assert_eq!(shown.profile_id, work);
    assert_eq!(shown.url, url, "the page that was shown reopens");
    assert_eq!(state.windows[&little].tab_ids, vec![shown.id.clone()]);
}
