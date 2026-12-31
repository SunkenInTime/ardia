use serde_json::{Map, Value, json};
use telemetry::Consent;

use super::memory::mb;
use super::platform::GpuWakeups;
use super::{ProcessWork, WorkSample, platform, work_share};
use crate::control_scope::PerScope;

static GPU_WAKEUPS: PerScope<Option<GpuSample>> = PerScope::new();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Reading {
    pub graphics_bytes: Option<u64>,
    pub webkit_bytes: Option<u64>,
    pub gpu: Option<GpuWakeups>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct GpuSample {
    at: i64,
    gpu: GpuWakeups,
    consent: Consent,
}

fn gpu_wakeups_per_s(before: Option<GpuSample>, after: &GpuSample) -> Option<f64> {
    let before =
        before.filter(|b| b.consent == after.consent && b.gpu.started == after.gpu.started)?;
    let work = |sample: &GpuSample| WorkSample {
        at: sample.at,
        work: ProcessWork {
            cpu_us: 0,
            wakeups: Some(sample.gpu.wakeups),
        },
    };
    let share = work_share(work(&before), work(after))?;
    share.wakeups_tenths_per_s.map(|n| n as f64 / 10.0)
}

pub(super) fn process_fields(
    now: i64,
    reading: Reading,
    last: &mut Option<GpuSample>,
    consent: Option<&Consent>,
) -> Map<String, Value> {
    let after = reading.gpu.zip(consent).map(|(gpu, consent)| GpuSample {
        at: now,
        gpu,
        consent: consent.clone(),
    });
    let before = std::mem::replace(last, after);
    let wakeups = last
        .as_ref()
        .and_then(|after| gpu_wakeups_per_s(before, after));
    let megabytes = |bytes: Option<u64>| bytes.map(|bytes| mb(bytes as f64));
    Map::from_iter([
        (
            "browser_graphics_mb".to_owned(),
            json!(megabytes(reading.graphics_bytes)),
        ),
        (
            "webkit_mb".to_owned(),
            json!(megabytes(reading.webkit_bytes)),
        ),
        ("gpu_wakeups_per_s".to_owned(), json!(wakeups)),
    ])
}

pub(super) fn sample(now: i64, consent: Option<&Consent>) -> Map<String, Value> {
    let reading = platform::process_tree();
    GPU_WAKEUPS.with(|last| process_fields(now, reading, last, consent))
}

#[cfg(test)]
mod tests;
