use super::Report;
use crate::choice::{CRASH_CURSOR, CRASHES_SINCE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window {
    pub written_after: i64,
    pub crashed_after: i64,
}

impl Window {
    pub(super) fn read(saved_number: impl Fn(&str) -> Option<i64>) -> Option<Self> {
        let written_after = saved_number(CRASH_CURSOR)?;
        let crashed_after = saved_number(CRASHES_SINCE)
            .or_else(|| saved_number("decidedAt"))
            .unwrap_or(0);
        Some(Self {
            written_after,
            crashed_after,
        })
    }

    pub(super) fn starting_at(self, at: i64) -> Self {
        Self {
            written_after: self.written_after.max(at),
            crashed_after: self.crashed_after.max(at),
        }
    }

    pub(super) fn takes(self, report: &Report) -> bool {
        report.file_time > self.written_after as f64 && report.time > self.crashed_after as f64
    }
}

#[cfg(test)]
#[path = "window/tests.rs"]
mod tests;
