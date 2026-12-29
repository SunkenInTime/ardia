use super::Task;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

fn percent_of_core(percent: f64) -> f64 {
    (percent.min(10_000.0) * 10.0).round() / 10.0
}

pub fn process_cpu_fields(tasks: &[Task]) -> Map<String, Value> {
    let mut slots = HashMap::with_capacity(tasks.len());
    let mut processes: Vec<(&str, f64)> = Vec::with_capacity(tasks.len());
    for task in tasks {
        let used = if task.cpu.is_finite() {
            task.cpu.max(0.0)
        } else {
            0.0
        };
        let key = task.pid.filter(|p| *p > 0).ok_or(task.id);
        let kind = match task.kind.as_str() {
            "browser" => "browser",
            "gpu" => "gpu",
            "renderer" => "renderer",
            _ => "helper",
        };
        let slot = *slots.entry(key).or_insert_with(|| {
            processes.push((kind, 0.0));
            processes.len() - 1
        });
        processes[slot].1 = processes[slot].1.max(used);
    }
    if !processes.iter().any(|(_, cpu)| *cpu > 0.0) {
        return Map::new();
    }
    let values = |kind: &'static str| {
        processes
            .iter()
            .filter(move |(k, _)| *k == kind)
            .map(|(_, c)| *c)
    };
    let sum = |kind| values(kind).sum::<f64>();
    let renderer_max = values("renderer").fold(0.0, f64::max);
    Map::from_iter([
        (
            "browser_cpu_now_pct".to_owned(),
            json!(percent_of_core(sum("browser"))),
        ),
        (
            "gpu_cpu_now_pct".to_owned(),
            json!(percent_of_core(sum("gpu"))),
        ),
        (
            "renderer_cpu_now_pct".to_owned(),
            json!(percent_of_core(sum("renderer"))),
        ),
        (
            "renderer_cpu_now_max_pct".to_owned(),
            json!(percent_of_core(renderer_max)),
        ),
        (
            "helper_cpu_now_pct".to_owned(),
            json!(percent_of_core(sum("helper"))),
        ),
    ])
}
