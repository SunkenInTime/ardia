use std::collections::{BTreeMap, VecDeque};

use parking_lot::Mutex;
use ui::plugins::inspector::{AccessAuditRow, AccessCountRow};

pub const MAX_AUDIT_ENTRIES: usize = 128;
pub const MAX_DETAIL_BYTES: usize = 256;

#[derive(Default)]
struct State {
    counts: BTreeMap<String, u64>,
    entries: VecDeque<AccessAuditRow>,
}

#[derive(Default)]
pub struct AccessAudit {
    state: Mutex<State>,
}

fn clip(text: &str) -> String {
    let clean = super::ledger::inert(text);
    if clean.len() <= MAX_DETAIL_BYTES {
        return clean;
    }
    let mut end = MAX_DETAIL_BYTES;
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &clean[..end])
}

impl AccessAudit {
    pub fn record(&self, domain: &str, detail: &str) {
        let mut state = self.state.lock();
        *state.counts.entry(domain.to_owned()).or_insert(0) += 1;
        if state.entries.len() >= MAX_AUDIT_ENTRIES {
            state.entries.pop_front();
        }
        state.entries.push_back(AccessAuditRow {
            at_ms: shell::diagnostics::now_ms(),
            domain: domain.to_owned(),
            detail: clip(detail),
        });
    }

    pub fn snapshot(&self) -> (Vec<AccessCountRow>, Vec<AccessAuditRow>) {
        let state = self.state.lock();
        let counts = state
            .counts
            .iter()
            .map(|(domain, calls)| AccessCountRow {
                domain: domain.clone(),
                calls: *calls,
            })
            .collect();
        let entries = state.entries.iter().cloned().collect();
        (counts, entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_counts_clips_details_and_caps_ring_buffer() {
        let audit = AccessAudit::default();
        for index in 0..(MAX_AUDIT_ENTRIES + 12) {
            audit.record("browser", &format!("call {index}"));
        }
        audit.record(
            "fs",
            &format!("read \u{202e}{}", "x".repeat(MAX_DETAIL_BYTES * 2)),
        );
        let (counts, entries) = audit.snapshot();
        assert_eq!(
            counts,
            vec![
                AccessCountRow {
                    domain: "browser".into(),
                    calls: (MAX_AUDIT_ENTRIES + 12) as u64,
                },
                AccessCountRow {
                    domain: "fs".into(),
                    calls: 1,
                },
            ]
        );
        assert_eq!(entries.len(), MAX_AUDIT_ENTRIES);
        let last = entries.last().unwrap();
        assert_eq!(last.domain, "fs");
        assert!(!last.detail.contains('\u{202e}'));
        assert!(last.detail.len() <= MAX_DETAIL_BYTES + "…".len());
    }
}
