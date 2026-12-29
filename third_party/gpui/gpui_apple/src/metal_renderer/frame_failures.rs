use std::{
    ptr::NonNull,
    time::{Duration, Instant},
};

use block2::RcBlock;
use gpui::GpuFrameFailures;
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_foundation::NSError;
use objc2_metal::{MTLCommandBuffer, MTLCommandBufferStatus, MTLDevice};
use parking_lot::Mutex;

const LOG_EVERY: Duration = Duration::from_secs(60);

pub(super) type CompletedFrame = dyn Fn(NonNull<ProtocolObject<dyn MTLCommandBuffer>>);

struct Failures {
    seen: GpuFrameFailures,
    unlogged: u64,
    quiet_until: Option<Instant>,
}

impl Failures {
    const fn new() -> Self {
        Self {
            seen: GpuFrameFailures {
                count: 0,
                last: None,
            },
            unlogged: 0,
            quiet_until: None,
        }
    }

    fn note(&mut self, reason: &str, now: Instant) -> Option<u64> {
        self.seen.count += 1;
        self.seen.last = Some(reason.to_owned());
        self.unlogged += 1;
        if self.quiet_until.is_some_and(|until| now < until) {
            return None;
        }
        self.quiet_until = Some(now + LOG_EVERY);
        Some(std::mem::take(&mut self.unlogged))
    }
}

static FAILURES: Mutex<Failures> = Mutex::new(Failures::new());

#[allow(missing_docs)]
pub fn gpu_frame_failures() -> GpuFrameFailures {
    FAILURES.lock().seen.clone()
}

fn line(device: &str, failures: u64, reason: &str) -> String {
    format!("{failures} frame(s) failed on {device} since the last such line: {reason}")
}

pub(super) fn report(device: &ProtocolObject<dyn MTLDevice>, reason: &str) {
    let failures = FAILURES.lock().note(reason, Instant::now());
    if let Some(failures) = failures {
        log::error!("{}", line(&device.name().to_string(), failures, reason));
    }
}

fn failure(
    status: MTLCommandBufferStatus,
    error: impl FnOnce() -> Option<Retained<NSError>>,
) -> Option<String> {
    (status == MTLCommandBufferStatus::Error).then(|| {
        error().map_or_else(
            || "Metal gave no reason".to_owned(),
            |error| {
                format!(
                    "{} {}: {}",
                    error.domain(),
                    error.code(),
                    error.localizedDescription()
                )
            },
        )
    })
}

pub(super) fn observer() -> RcBlock<CompletedFrame> {
    RcBlock::new(|frame: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
        let frame = unsafe { frame.as_ref() };
        if let Some(reason) = failure(frame.status(), || frame.error()) {
            report(&frame.device(), &reason);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSString;

    #[test]
    fn a_driver_that_fails_every_frame_logs_once_a_minute_and_counts_them_all() {
        let start = Instant::now();
        let mut failures = Failures::new();
        let lines: Vec<_> = (0..120 * 150)
            .filter_map(|frame| {
                let since = Duration::from_secs(1) * frame / 120;
                Some((
                    since,
                    failures.note(&format!("error {frame}"), start + since)?,
                ))
            })
            .collect();
        assert_eq!(
            lines,
            [
                (Duration::ZERO, 1),
                (LOG_EVERY, 120 * 60),
                (LOG_EVERY * 2, 120 * 60)
            ]
        );
        assert_eq!(
            failures.seen,
            GpuFrameFailures {
                count: 120 * 150,
                last: Some("error 17999".to_owned()),
            },
            "the last error is kept even when it wasn't logged"
        );
    }

    #[test]
    fn every_order_of_failures_and_pauses_keeps_lines_apart_and_loses_no_failure() {
        const PAUSES: [u64; 4] = [0, 1, 59, 60];
        for code in 0..PAUSES.len().pow(6) {
            let mut now = Instant::now();
            let mut failures = Failures::new();
            let mut last_line = None;
            let mut told = 0;
            for step in 0..6 {
                now += Duration::from_secs(PAUSES[code / PAUSES.len().pow(step) % PAUSES.len()]);
                let line = failures.note("error", now);
                let due = last_line.is_none_or(|last| now - last >= LOG_EVERY);
                assert_eq!(line.is_some(), due, "{code} at {step}");
                if let Some(count) = line {
                    told += count;
                    last_line = Some(now);
                }
                assert_eq!(told + failures.unlogged, u64::from(step) + 1);
                assert_eq!(failures.seen.count, u64::from(step) + 1);
            }
        }
    }

    #[test]
    fn only_a_frame_metal_marks_as_failed_is_reported_and_with_its_reason() {
        for status in [
            MTLCommandBufferStatus::NotEnqueued,
            MTLCommandBufferStatus::Enqueued,
            MTLCommandBufferStatus::Committed,
            MTLCommandBufferStatus::Scheduled,
            MTLCommandBufferStatus::Completed,
        ] {
            assert_eq!(failure(status, || panic!("asked for an error")), None);
        }
        let error = unsafe {
            NSError::errorWithDomain_code_userInfo(
                &NSString::from_str("MTLCommandBufferErrorDomain"),
                2,
                None,
            )
        };
        let reason = failure(MTLCommandBufferStatus::Error, || Some(error)).expect("a reason");
        assert!(
            reason.starts_with("MTLCommandBufferErrorDomain 2: "),
            "{reason}"
        );
        assert_eq!(
            failure(MTLCommandBufferStatus::Error, || None).as_deref(),
            Some("Metal gave no reason")
        );
        assert_eq!(
            line("Intel Iris Plus Graphics", 3, "reason"),
            "3 frame(s) failed on Intel Iris Plus Graphics since the last such line: reason"
        );
    }
}
