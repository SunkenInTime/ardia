use super::*;
use crate::telemetry_events::{FIRST_MEMORY_SAMPLE, MEMORY_SAMPLE_EVERY, MIN_WORK_WINDOW_MS};

const MIB: u64 = 1_048_576;

fn consent(period: &str) -> Consent {
    Consent::from_epoch(period).expect("a period")
}

fn gpu(started: u64, wakeups: u64) -> Reading {
    Reading {
        gpu: Some(GpuWakeups { started, wakeups }),
        ..Reading::default()
    }
}

#[test]
fn every_sample_after_the_first_carries_the_rate_since_the_one_before() {
    assert_eq!(FIRST_MEMORY_SAMPLE.as_secs(), 600);
    assert_eq!(MEMORY_SAMPLE_EVERY.as_secs(), 3_600);
    let on = consent("a");
    let mut last = None;
    let mut now = FIRST_MEMORY_SAMPLE.as_millis() as i64;
    let first = process_fields(now, gpu(5, 1_000), &mut last, Some(&on));
    assert_eq!(first["gpu_wakeups_per_s"], Value::Null);
    let mut wakeups = 1_000;
    for per_s in [27, 0, 1_500] {
        now += MEMORY_SAMPLE_EVERY.as_millis() as i64;
        wakeups += per_s * MEMORY_SAMPLE_EVERY.as_secs();
        let next = process_fields(now, gpu(5, wakeups), &mut last, Some(&on));
        assert_eq!(next["gpu_wakeups_per_s"], json!(per_s as f64));
    }
}

#[test]
fn a_rate_never_spans_a_restart_a_new_sharing_period_or_a_short_window() {
    let (on, later) = (consent("a"), consent("b"));
    let rate = |after_ms, after: Reading, token: Option<&Consent>| {
        let mut last = None;
        process_fields(0, gpu(5, 10), &mut last, Some(&on));
        let fields = process_fields(after_ms, after, &mut last, token);
        (fields["gpu_wakeups_per_s"].clone(), last.is_some())
    };
    let hour = 3_600_000;
    assert_eq!(rate(hour, gpu(5, 36_010), Some(&on)), (json!(10.0), true));
    assert_eq!(rate(hour, gpu(6, 36_010), Some(&on)), (Value::Null, true));
    assert_eq!(
        rate(hour, gpu(5, 36_010), Some(&later)),
        (Value::Null, true)
    );
    assert_eq!(rate(hour, gpu(5, 36_010), None), (Value::Null, false));
    assert_eq!(rate(hour, gpu(5, 9), Some(&on)), (Value::Null, true));
    assert_eq!(
        rate(hour, Reading::default(), Some(&on)),
        (Value::Null, false)
    );
    let short = MIN_WORK_WINDOW_MS - 1;
    assert_eq!(rate(short, gpu(5, 36_010), Some(&on)), (Value::Null, true));
}

#[test]
fn an_os_that_reads_nothing_sends_the_same_fields_empty_and_zero_stays_zero() {
    let on = consent("a");
    let empty = process_fields(0, Reading::default(), &mut None, Some(&on));
    let read = Reading {
        graphics_bytes: Some(88 * MIB),
        webkit_bytes: Some(0),
        ..gpu(5, 10)
    };
    let filled = process_fields(0, read, &mut None, Some(&on));
    assert!(empty.values().all(Value::is_null));
    assert!(empty.keys().eq(filled.keys()));
    assert_eq!(filled["browser_graphics_mb"], 88);
    assert_eq!(filled["webkit_mb"], 0);
}
