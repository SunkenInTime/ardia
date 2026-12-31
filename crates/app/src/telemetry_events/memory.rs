use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{Map, Value, json};
use state::BrowserState;
use state::tabs::Tab;
use telemetry::{Consent, still_valid};

use super::{
    HANGS, HOUR_MS, MAIN_WORK, STARTED_AT, WorkSample, coordinator, now_ms, platform,
    process_cpu_fields, process_tree, work_fields, work_share,
};
use crate::coordinator::AppCoordinator;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub kind: String,
    pub memory: f64,
    pub cpu: f64,
    pub pid: Option<i64>,
    pub id: i64,
}

pub fn tasks_of(reply: &Value) -> Vec<Task> {
    let list = reply
        .as_array()
        .or_else(|| reply["tasks"].as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();
    list.iter()
        .map(|task| Task {
            kind: match task["type"].as_str().unwrap_or("unknown") {
                "utility" if is_network_service(task) => "network",
                kind => kind,
            }
            .to_owned(),
            memory: task["memory"].as_f64().unwrap_or(0.0),
            cpu: task["cpu"].as_f64().unwrap_or(0.0),
            pid: task["pid"].as_i64(),
            id: task["id"].as_i64().unwrap_or(0),
        })
        .collect()
}

fn is_network_service(task: &Value) -> bool {
    task["title"]
        .as_str()
        .is_some_and(|title| title.ends_with("Network Service"))
}

pub(super) fn mb(bytes: f64) -> i64 {
    (bytes / 1_048_576.0).round() as i64
}

pub fn memory_fields(tasks: &[Task]) -> Option<Map<String, Value>> {
    let (mut total, mut browser, mut gpu, mut renderers) = (0.0, 0.0, 0.0, 0);
    let (mut pages, mut largest_page, mut pages_read, mut network) = (0.0, 0.0_f64, true, 0.0);
    let mut count = |kind: &str, memory: f64| {
        total += memory;
        match kind {
            "browser" => browser += memory,
            "gpu" => gpu += memory,
            "renderer" => {
                renderers += 1;
                pages += memory;
                largest_page = largest_page.max(memory);
                pages_read &= memory > 0.0;
            }
            "network" => network += memory,
            _ => {}
        }
    };
    let mut processes = HashMap::with_capacity(tasks.len());
    for task in tasks {
        let memory = task.memory.max(0.0);
        if let Some(pid) = task.pid.filter(|pid| *pid > 0) {
            let (_, peak) = processes.entry(pid).or_insert((task.kind.as_str(), memory));
            *peak = peak.max(memory);
        } else {
            count(&task.kind, memory);
        }
    }
    for (kind, memory) in processes.into_values() {
        count(kind, memory);
    }
    if total <= 0.0 {
        return None;
    }
    let mut props = process_cpu_fields(tasks);
    props.insert("total_mb".into(), json!(mb(total)));
    props.insert("browser_mb".into(), json!(mb(browser)));
    props.insert("gpu_mb".into(), json!(mb(gpu)));
    props.insert("renderer_processes".into(), json!(renderers));
    props.insert("renderer_mb".into(), json!(pages_read.then(|| mb(pages))));
    props.insert(
        "renderer_max_mb".into(),
        json!(pages_read.then(|| mb(largest_page))),
    );
    props.insert(
        "network_mb".into(),
        json!((network > 0.0).then(|| mb(network))),
    );
    Some(props)
}

fn main_process_work(now: i64) -> Map<String, Value> {
    let Some(work) = platform::process_work() else {
        return Map::new();
    };
    let after = WorkSample { at: now, work };
    let before = MAIN_WORK.lock().replace(after);
    work_fields(before.and_then(|before| work_share(before, after)))
}

pub(super) fn take_hangs(consent: Option<&Consent>) -> Map<String, Value> {
    let taken = HANGS
        .with(|hangs| hangs.taken.take(consent))
        .unwrap_or_default();
    if taken.is_empty() {
        return Map::new();
    }
    let mut props = Map::new();
    for field in [
        "renderer_unresponsive",
        "renderer_unresponsive_exited",
        "renderer_unresponsive_under_5s",
        "renderer_unresponsive_5_30s",
        "renderer_unresponsive_30s_2m",
        "renderer_unresponsive_over_2m",
    ] {
        props.insert(field.into(), json!(taken.get(field).copied().unwrap_or(0)));
    }
    props
}

pub(super) fn tab_fields(state: &BrowserState) -> Map<String, Value> {
    let count = |wanted: fn(&Tab) -> bool| state.tabs.values().filter(|tab| wanted(tab)).count();
    Map::from_iter([
        ("tabs".to_owned(), json!(state.tabs.len())),
        ("awake_tabs".to_owned(), json!(count(|t| t.page.has_page()))),
        (
            "sleeping_tabs".to_owned(),
            json!(count(|t| t.page.is_asleep())),
        ),
        ("pinned_tabs".to_owned(), json!(count(Tab::is_pinned))),
        ("windows".to_owned(), json!(state.windows.len())),
        (
            "memory_saver".to_owned(),
            json!(state.settings.memory_saver),
        ),
        (
            "interface".to_owned(),
            json!(state.settings.interface_style.key()),
        ),
    ])
}

pub fn sample_memory() {
    let consent = crate::counted::token();
    if !still_valid(consent.as_ref()) {
        return;
    }
    let Some(coordinator) = coordinator() else {
        return;
    };
    let mut facts = tab_fields(&coordinator.shown_state());
    facts.extend(process_tree::sample(now_ms(), consent.as_ref()));
    let scope = crate::control_scope::ControlScope::current();
    coordinator.post(move |coordinator| list_tasks(coordinator, consent, facts, true, scope));
}

fn list_tasks(
    coordinator: &AppCoordinator,
    consent: Option<Consent>,
    facts: Map<String, Value>,
    warm_up: bool,
    scope: crate::control_scope::ControlScope,
) {
    let Some(engine) = coordinator.engine() else {
        return;
    };
    let reply = engine.call_service("ac_tasks_list", "", "{}");
    let me = coordinator.weak();
    coordinator.spawn(async move {
        let tasks = reply
            .await
            .map(|reply| tasks_of(&reply))
            .unwrap_or_default();
        if warm_up {
            crate::counted::schedule_under("memory-sample", Duration::from_secs(2), move || {
                if let Some(coordinator) = me.upgrade() {
                    coordinator.post(move |coordinator| {
                        list_tasks(coordinator, consent, facts, false, scope)
                    });
                }
            });
            return;
        }
        scope.run(|| send_memory(&tasks, facts, consent.as_ref()));
    });
}

fn send_memory(tasks: &[Task], facts: Map<String, Value>, consent: Option<&Consent>) {
    if !still_valid(consent) {
        return;
    }
    if let Some(props) = memory_event_props(tasks, facts, consent) {
        telemetry::capture_for("perf_memory", props, consent);
    }
}

pub(super) fn memory_event_props(
    tasks: &[Task],
    facts: Map<String, Value>,
    consent: Option<&Consent>,
) -> Option<Map<String, Value>> {
    let mut props = memory_fields(tasks)?;
    props.extend(facts);
    props.extend(main_process_work(now_ms()));
    props.extend(take_hangs(consent));
    props.insert(
        "stop_breathing_s".into(),
        json!(ui::content::stop_breathing::take_stop_breathing_s()),
    );
    let started = STARTED_AT.load(Ordering::Relaxed);
    props.insert(
        "uptime_hours".into(),
        json!(((now_ms() - started) as f64 / HOUR_MS as f64).round() as i64),
    );
    Some(props)
}
