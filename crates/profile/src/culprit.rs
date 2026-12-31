use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use flight_recorder::{EventKind, FlightEvent};
use parking_lot::Mutex;

use crate::names::{StallCulprit, field_name};

pub(crate) const UNATTRIBUTED: &str = "unattributed";
const BURST_CHANGES: u32 = 8;
const RECENT_NS: u64 = 50_000_000;

pub(crate) static STALLS_BY: [AtomicU64; StallCulprit::COUNT] =
    [const { AtomicU64::new(0) }; StallCulprit::COUNT];
pub(crate) static FOCUS_BURSTS: AtomicU64 = AtomicU64::new(0);
pub(crate) static IDLE_TRANSACTIONS_STUCK: AtomicU64 = AtomicU64::new(0);
static FOCUS: Mutex<Burst> = Mutex::new(Burst::NONE);

#[derive(Clone, Copy)]
struct Burst {
    began_ns: u64,
    last_ns: u64,
    changes: u32,
}

impl Burst {
    const NONE: Self = Self {
        began_ns: 0,
        last_ns: 0,
        changes: 0,
    };

    fn changed(&mut self, at_ns: u64) {
        if self.changes == 0 || at_ns.saturating_sub(self.last_ns) > RECENT_NS {
            self.began_ns = at_ns;
            self.changes = 0;
        }
        self.last_ns = at_ns;
        self.changes = self.changes.saturating_add(1);
    }
}

pub(crate) fn focus_changed(at_ns: u64) {
    let mut focus = FOCUS.lock();
    focus.changed(at_ns);
    let burst = *focus;
    drop(focus);
    if burst.changes == BURST_CHANGES {
        count_since(&FOCUS_BURSTS, burst.began_ns);
    }
}

pub(crate) fn count_since(counter: &AtomicU64, began_ns: u64) {
    crate::record::within_this_period(began_ns, || {
        counter.fetch_add(1, Relaxed);
    });
}

impl StallCulprit {
    pub(crate) fn of(name: &str) -> Self {
        let name = field_name(name);
        let known = Self::ALL.iter().copied().find(|kind| kind.name() == name);
        known.unwrap_or(if name.starts_with("frame_") {
            Self::FramePresent
        } else {
            Self::OtherWork
        })
    }

    pub(crate) fn before(stall_ns: u64, events: &[FlightEvent]) -> Self {
        let mut focus = Burst::NONE;
        let mut last = (0, Self::OsEventLoop);
        for event in events {
            let at_ns = event.timestamp_ns;
            let kind = match event.kind {
                EventKind::FocusChange => {
                    focus.changed(at_ns);
                    continue;
                }
                EventKind::FrameStart | EventKind::FrameEnd => Self::FramePresent,
                EventKind::EngineIpcSend => Self::IpcWait,
                EventKind::EngineIpcRecv => Self::EngineReply,
                _ => continue,
            };
            if at_ns >= last.0 {
                last = (at_ns, kind);
            }
        }
        let recent = |at_ns| stall_ns.saturating_sub(at_ns) <= RECENT_NS;
        if focus.changes >= BURST_CHANGES && recent(focus.last_ns) {
            Self::FocusChangeBurst
        } else if recent(last.0) {
            last.1
        } else {
            Self::OsEventLoop
        }
    }
}

#[cfg(test)]
pub(crate) fn reset_for_tests() {
    *FOCUS.lock() = Burst::NONE;
    for counter in STALLS_BY
        .iter()
        .chain([&FOCUS_BURSTS, &IDLE_TRANSACTIONS_STUCK])
    {
        counter.store(0, Relaxed);
    }
}

#[cfg(all(test, feature = "enabled"))]
mod tests;
