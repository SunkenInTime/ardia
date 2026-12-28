use ardia_state::model::PageEngine;
use ardia_state::settings::EngineMode;
use serde_json::{Map, Value};

use super::{Lab, LabOptions};

fn counts() -> Map<String, Value> {
    crate::webkit::telemetry::take_for(ardia_telemetry::consent_now().as_ref())
}

fn count(field: &str) -> u64 {
    counts()[field].as_u64().unwrap_or(0)
}

fn sharing_off_lab() -> Lab {
    let lab = Lab::new(LabOptions {
        telemetry: true,
        ..LabOptions::default()
    });
    lab.sharing(false);
    lab
}

#[test]
fn switch_consent_a_swap_begun_before_sharing_turned_on_is_never_counted() {
    let lab = sharing_off_lab();
    let url = format!("{}/", lab.origin("swap"));
    let tab = lab.open(&url);
    let id = futures::executor::block_on(lab.app.hold_page_for_swap(
        &tab,
        PageEngine::Webkit,
        &url,
        true,
    ))
    .expect("the swap starts");
    lab.sharing(true);
    let _ = counts();
    lab.app.finish_swap(&tab, id, false);
    assert_eq!(
        count("engine_switches"),
        0,
        "the switch started while sharing was off"
    );
}

#[test]
fn switch_consent_an_engine_mode_change_begun_before_sharing_turned_on_is_never_counted() {
    let lab = sharing_off_lab();
    lab.open(&format!("{}/", lab.origin("mode")));
    lab.engine
        .set_evaluator(|_, body| Ok(body.contains("defaultValue").then_some(Value::Bool(true))));
    lab.app.change_engine_mode(EngineMode::Webkit);
    lab.settle();
    assert_eq!(lab.app.engine_mode_pending(), Some(EngineMode::Webkit));
    lab.sharing(true);
    let _ = counts();
    lab.app.answer_confirm(1, false);
    lab.settle();
    assert_eq!(
        lab.app.engine_mode_pending(),
        None,
        "the change was cancelled"
    );
    assert_eq!(
        count("engine_mode_changes_cancelled"),
        0,
        "the change started while sharing was off"
    );
}

fn seen_under() -> std::sync::Arc<parking_lot::Mutex<Vec<Option<ardia_telemetry::Consent>>>> {
    std::sync::Arc::default()
}

#[test]
fn switch_consent_every_counted_continuation_keeps_the_consent_it_began_under() {
    let lab = sharing_off_lab();
    let began = crate::counted::token();
    assert!(began.is_none());
    let seen = seen_under();
    let (task_go, task_wait) = futures::channel::oneshot::channel::<()>();
    let task_seen = seen.clone();
    lab.app.spawn_under(began.clone(), async move {
        let _ = task_wait.await;
        task_seen.lock().push(crate::counted::token());
    });
    let posted_seen = seen.clone();
    lab.app.post_under(began.clone(), move |_| {
        posted_seen.lock().push(crate::counted::token());
    });
    let later_seen = seen.clone();
    assert!(lab.app.later_under(
        "race-later",
        began.clone(),
        std::time::Duration::from_millis(30),
        move |_| later_seen.lock().push(crate::counted::token()),
    ));
    let (thread_go, thread_wait) = std::sync::mpsc::channel::<()>();
    let thread_seen = seen.clone();
    crate::counted::thread_under("race-thread", began, move || {
        let _ = thread_wait.recv();
        thread_seen.lock().push(crate::counted::token());
    })
    .expect("the thread starts");
    lab.sharing(true);
    let _ = task_go.send(());
    let _ = thread_go.send(());
    lab.settle_until("every continuation ran", |_| seen.lock().len() == 4);
    assert!(
        seen.lock().iter().all(Option::is_none),
        "a continuation picked up the consent from after sharing turned on"
    );
}

#[test]
fn switch_consent_a_webkit_load_waiting_on_a_domain_lookup_counts_under_the_load_s_consent() {
    let lab = sharing_off_lab();
    let _off = super::offer_webkit();
    lab.app.hook_site_gate_here();
    lab.engine.gate().hold_services(&["ac_registrable_domains"]);
    let state = lab.state();
    let profile = state
        .profiles
        .values()
        .next()
        .map(|p| p.engine_profile())
        .expect("a profile");
    let url = format!("https://gate-{}.lookup.example/", lab.serial);
    let held = crate::webkit::site_gate::hold(&profile, &url, None, None, Box::new(|| {}));
    assert!(held.is_ok(), "the load waits at the site gate");
    lab.settle();
    assert!(
        !lab.held_replies().is_empty(),
        "the load waits on its domain lookup"
    );
    lab.sharing(true);
    let _ = counts();
    lab.drain();
    lab.settle_until("the gate let the load go", |_| {
        crate::webkit::site_gate::pending() == 0
    });
    assert_eq!(
        gate_counts(),
        0,
        "the load started while sharing was off, so its gate outcome isn't counted"
    );
    let later = format!("https://gate-on-{}.lookup.example/", lab.serial);
    let held = crate::webkit::site_gate::hold(&profile, &later, None, None, Box::new(|| {}));
    assert!(held.is_ok());
    lab.settle();
    lab.drain();
    lab.settle_until("the second load went through", |_| {
        crate::webkit::site_gate::pending() == 0
    });
    assert!(
        gate_counts() > 0,
        "a load started with sharing on is counted, so the check above isn't vacuous"
    );
}

fn gate_counts() -> u64 {
    counts()
        .iter()
        .filter(|(field, _)| {
            field.starts_with("site_data_gate") || field.as_str() == "site_data_sites_unresolved"
        })
        .filter_map(|(_, value)| value.as_u64())
        .sum()
}
