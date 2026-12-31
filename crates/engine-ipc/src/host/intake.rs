use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, Thread};

use super::ledger::{Ledger, locked};
use super::{Clock, DELIVERY_RETRY};
use crate::epoch::{EngineEpoch, Stamped};
use crate::message::{EngineEvent, EngineMessage};

pub(super) struct Intake {
    pub(super) epoch: EngineEpoch,
    pub(super) backlog: SyncSender<Stamped<EngineEvent>>,
    pub(super) last_frame_ms: Arc<AtomicU64>,
    pub(super) dropped: Arc<AtomicU64>,
    pub(super) clock: Clock,
    pub(super) ledger: Arc<Mutex<Ledger>>,
    pub(super) resync_owed: bool,
    pub(super) delivering: bool,
    pub(super) supervisor: Thread,
}

impl Intake {
    pub(super) fn accept(&mut self, message: EngineMessage) {
        let frame_ms = self.clock.now_ms().max(1);
        if self.delivering && self.last_frame_ms.swap(frame_ms, Ordering::AcqRel) == 0 {
            self.supervisor.unpark();
        }
        if self.resync_owed {
            let resync = locked(&self.ledger).resync();
            self.resync_owed = !self.queue(resync);
        }
        locked(&self.ledger).received(self.epoch, &message);
        if let Some(event) = message.into_event(self.epoch)
            && (self.resync_owed || !self.queue(event))
        {
            self.resync_owed = true;
            if self.dropped.fetch_add(1, Ordering::AcqRel) == 0 {
                self.supervisor.unpark();
            }
        }
    }

    fn queue(&mut self, value: EngineEvent) -> bool {
        let sent = self.backlog.try_send(Stamped {
            epoch: self.epoch,
            value,
        });
        self.delivering = !matches!(sent, Err(TrySendError::Disconnected(_)));
        sent.is_ok()
    }
}

pub(super) fn deliver_loop(
    pending: Receiver<Stamped<EngineEvent>>,
    events: SyncSender<Stamped<EngineEvent>>,
    cancelled: Arc<AtomicBool>,
) {
    while let Ok(mut next) = pending.recv() {
        loop {
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            match events.try_send(next) {
                Ok(()) => break,
                Err(TrySendError::Disconnected(_)) => return,
                Err(TrySendError::Full(back)) => {
                    next = back;
                    thread::park_timeout(DELIVERY_RETRY);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::sync_channel;
    use std::time::Instant;

    use super::*;
    use crate::message::Command;

    const TAB: u64 = 7;
    const STEPS: u32 = 10;

    fn page(number: u64) -> String {
        format!("https://ardia.dev/{number}")
    }

    fn intake(capacity: usize) -> (Intake, Receiver<Stamped<EngineEvent>>) {
        let (backlog, pending) = sync_channel(capacity);
        let ledger = Arc::<Mutex<Ledger>>::default();
        locked(&ledger).hand_over_to(EngineEpoch(1));
        locked(&ledger).sent(&Command::Navigate {
            tab: TAB,
            url: page(0),
        });
        let intake = Intake {
            epoch: EngineEpoch(1),
            backlog,
            last_frame_ms: Arc::default(),
            dropped: Arc::default(),
            clock: Clock {
                origin: Instant::now(),
            },
            ledger,
            resync_owed: false,
            delivering: true,
            supervisor: thread::current(),
        };
        (intake, pending)
    }

    fn read_one(pending: &Receiver<Stamped<EngineEvent>>, shown: &mut u64) -> bool {
        let Ok(event) = pending.try_recv() else {
            return false;
        };
        match event.value {
            EngineEvent::NavigationCommitted { url, .. } => {
                assert_eq!(url, page(*shown + 1), "a gap reached the UI unannounced");
                *shown += 1;
            }
            EngineEvent::Resynced { pages, .. } => {
                let url = pages.first().map(|page| page.url.to_string());
                let newest = (*shown..=u64::from(STEPS)).find(|&at| url == Some(page(at)));
                assert!(newest.is_some(), "a resync went back to {url:?}");
                *shown = newest.unwrap_or(*shown);
            }
            other => unreachable!("only pages were sent: {other:?}"),
        }
        true
    }

    #[test]
    fn every_order_of_commits_and_reads_announces_a_gap_before_anything_after_it() {
        for capacity in 1..=3 {
            for walk in 0..1u32 << STEPS {
                let (mut intake, pending) = intake(capacity);
                let (mut committed, mut shown) = (0, 0);
                for step in 0..STEPS {
                    if (walk >> step) & 1 == 0 {
                        committed += 1;
                        intake.accept(EngineMessage::NavigationCommitted {
                            tab: TAB,
                            url: page(committed),
                        });
                    } else {
                        read_one(&pending, &mut shown);
                    }
                }
                while read_one(&pending, &mut shown) {}
                intake.accept(EngineMessage::HeartbeatAck { nonce: 1 });
                while read_one(&pending, &mut shown) {}
                assert_eq!(shown, committed, "capacity {capacity}, walk {walk:b}");
            }
        }
    }

    #[test]
    fn a_reader_with_nobody_to_deliver_to_still_keeps_the_last_page() {
        let (mut intake, pending) = intake(1);
        drop(pending);
        for number in 1..=2 {
            intake.accept(EngineMessage::NavigationCommitted {
                tab: TAB,
                url: page(number),
            });
        }
        assert!(!intake.delivering);
        let handed = locked(&intake.ledger).hand_over_to(EngineEpoch(2));
        let urls: Vec<_> = handed.iter().map(|page| page.url.to_string()).collect();
        assert_eq!(urls, [page(2)]);
    }
}
