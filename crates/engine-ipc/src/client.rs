use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::thread::Thread;

use crate::epoch::{EngineEpoch, EpochFence, FenceVerdict, Stamped};
use crate::message::{Command, EngineEvent};
use crate::surface::{SurfaceFrame, SurfaceSlot};

pub const LIFECYCLE_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommandSeq(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackpressureError {
    Full(Command),
    Disconnected(Command),
    TooLarge(Command),
    EngineReplaced(Command),
}

impl std::fmt::Display for BackpressureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackpressureError::Full(_) => write!(f, "the engine command queue is full"),
            BackpressureError::Disconnected(_) => write!(f, "the engine host has stopped"),
            BackpressureError::TooLarge(_) => write!(
                f,
                "the command does not fit in one {} byte engine frame",
                crate::frame::MAX_PAYLOAD_LEN
            ),
            BackpressureError::EngineReplaced(_) => write!(
                f,
                "the engine this command was meant for is gone; poll for its replacement first"
            ),
        }
    }
}

impl std::error::Error for BackpressureError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PollSummary {
    pub delivered: usize,
    pub dropped_stale: usize,
    pub surface_updated: bool,
    pub epoch_advanced: bool,
    pub host_gone: bool,
    pub refused_commands: u64,
}

#[derive(Debug)]
pub(crate) struct OutboundCommand {
    pub(crate) seq: CommandSeq,
    pub(crate) epoch: EngineEpoch,
    pub(crate) command: Command,
}

pub(crate) struct HostSide {
    pub(crate) commands: Receiver<OutboundCommand>,
    pub(crate) events: SyncSender<Stamped<EngineEvent>>,
    pub(crate) lifecycle: SyncSender<Stamped<EngineEvent>>,
    pub(crate) published_epoch: Arc<AtomicU64>,
    pub(crate) refused: Arc<AtomicU64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClosingTab {
    tab: u64,
    seq: CommandSeq,
    epoch: EngineEpoch,
}

struct HostWaker(Thread);

impl Drop for HostWaker {
    fn drop(&mut self) {
        self.0.unpark();
    }
}

pub struct EngineClient {
    commands: SyncSender<OutboundCommand>,
    events: Receiver<Stamped<EngineEvent>>,
    lifecycle: Receiver<Stamped<EngineEvent>>,
    published_epoch: Arc<AtomicU64>,
    fence: EpochFence,
    surface: SurfaceSlot,
    closing: Vec<ClosingTab>,
    announced: EngineEpoch,
    target: EngineEpoch,
    refused: Arc<AtomicU64>,
    held: Option<Stamped<EngineEvent>>,
    next_seq: u64,
    dropped_stale_total: u64,
    host_waker: Option<HostWaker>,
}

pub(crate) fn connect(command_capacity: usize, event_capacity: usize) -> (EngineClient, HostSide) {
    let (command_tx, command_rx) = sync_channel(command_capacity);
    let (event_tx, event_rx) = sync_channel(event_capacity);
    let (lifecycle_tx, lifecycle_rx) = sync_channel(LIFECYCLE_CAPACITY);
    let published_epoch = Arc::new(AtomicU64::new(EngineEpoch::NONE.get()));
    let refused = Arc::new(AtomicU64::new(0));
    let client = EngineClient {
        commands: command_tx,
        events: event_rx,
        lifecycle: lifecycle_rx,
        published_epoch: Arc::clone(&published_epoch),
        fence: EpochFence::default(),
        surface: SurfaceSlot::default(),
        closing: Vec::new(),
        announced: EngineEpoch::NONE,
        target: EngineEpoch::FIRST,
        refused: Arc::clone(&refused),
        held: None,
        next_seq: 1,
        dropped_stale_total: 0,
        host_waker: None,
    };
    (
        client,
        HostSide {
            commands: command_rx,
            events: event_tx,
            lifecycle: lifecycle_tx,
            published_epoch,
            refused,
        },
    )
}

impl EngineClient {
    pub(crate) fn wake_with(&mut self, host_thread: Thread) {
        self.host_waker = Some(HostWaker(host_thread));
    }

    fn wake_host(&self) {
        if let Some(HostWaker(host)) = &self.host_waker {
            host.unpark();
        }
    }

    pub fn submit_command(&mut self, command: Command) -> Result<CommandSeq, BackpressureError> {
        if !command.fits_in_a_frame() {
            return Err(BackpressureError::TooLarge(command));
        }
        let epoch = self.target;
        if self.published_epoch.load(Ordering::Acquire) > epoch.get() {
            return Err(BackpressureError::EngineReplaced(command));
        }
        let seq = CommandSeq(self.next_seq);
        let closing = match command {
            Command::Close { tab } => Some(tab),
            Command::Navigate { .. } | Command::Resize { .. } => None,
        };
        let outbound = OutboundCommand {
            seq,
            epoch,
            command,
        };
        match self.commands.try_send(outbound) {
            Ok(()) => {
                if let Some(tab) = closing {
                    self.surface.forget(tab);
                    self.closing.push(ClosingTab { tab, seq, epoch });
                }
                self.next_seq = self.next_seq.wrapping_add(1).max(1);
                self.wake_host();
                Ok(seq)
            }
            Err(TrySendError::Full(outbound)) => Err(BackpressureError::Full(outbound.command)),
            Err(TrySendError::Disconnected(outbound)) => {
                Err(BackpressureError::Disconnected(outbound.command))
            }
        }
    }

    pub fn poll_events(
        &mut self,
        out: &mut Vec<Stamped<EngineEvent>>,
        budget: usize,
    ) -> PollSummary {
        let mut summary = PollSummary {
            epoch_advanced: self
                .fence
                .observe(EngineEpoch(self.published_epoch.load(Ordering::Acquire))),
            refused_commands: self.refused.swap(0, Ordering::AcqRel),
            ..PollSummary::default()
        };
        self.drain_lifecycle(out, &mut summary, budget);
        while summary.delivered + summary.dropped_stale < budget {
            let next = match self.held.take() {
                Some(held) => held,
                None => match self.events.try_recv() {
                    Ok(stamped) => stamped,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        summary.host_gone = true;
                        break;
                    }
                },
            };
            if self.awaits_its_start(next.epoch) {
                self.drain_lifecycle(out, &mut summary, budget);
                if self.awaits_its_start(next.epoch) {
                    self.held = Some(next);
                    break;
                }
            }
            self.accept(next, out, &mut summary);
        }
        let current = self.fence.current();
        self.closing.retain(|closing| closing.epoch >= current);
        self.dropped_stale_total = self
            .dropped_stale_total
            .saturating_add(summary.dropped_stale as u64);
        summary
    }

    fn drain_lifecycle(
        &mut self,
        out: &mut Vec<Stamped<EngineEvent>>,
        summary: &mut PollSummary,
        budget: usize,
    ) {
        let mut made_room = false;
        while summary.delivered + summary.dropped_stale < budget {
            match self.lifecycle.try_recv() {
                Ok(stamped) => {
                    made_room = true;
                    self.accept(stamped, out, summary);
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if made_room {
            self.wake_host();
        }
    }

    fn awaits_its_start(&self, epoch: EngineEpoch) -> bool {
        epoch > self.announced && epoch >= self.fence.current()
    }

    fn accept(
        &mut self,
        stamped: Stamped<EngineEvent>,
        out: &mut Vec<Stamped<EngineEvent>>,
        summary: &mut PollSummary,
    ) {
        if let EngineEvent::Surface(frame) = stamped.value {
            let before = self.fence.current();
            let closed = self
                .closing
                .iter()
                .any(|closing| closing.tab == frame.tab && closing.epoch >= frame.epoch);
            if !closed && self.surface.offer(&mut self.fence, frame) {
                summary.surface_updated = true;
                summary.epoch_advanced |= self.fence.current() != before;
                summary.delivered += 1;
            } else {
                summary.dropped_stale += 1;
            }
            return;
        }
        let verdict = self.fence.admit(stamped.epoch);
        if verdict.admitted() {
            summary.epoch_advanced |= !matches!(verdict, FenceVerdict::Current);
            match stamped.value {
                EngineEvent::Started { .. } => {
                    self.announced = self.announced.max(stamped.epoch);
                    self.target = stamped.epoch;
                }
                EngineEvent::Lost { .. } => {
                    self.target = stamped.epoch.next().unwrap_or(stamped.epoch);
                }
                EngineEvent::CommandAck { seq: acked } | EngineEvent::Resynced { acked, .. } => {
                    self.closing.retain(|closing| {
                        closing.seq > CommandSeq(acked) || closing.epoch != stamped.epoch
                    });
                }
                EngineEvent::Ready
                | EngineEvent::Overflowed { .. }
                | EngineEvent::NavigationCommitted { .. }
                | EngineEvent::Surface(_) => {}
            }
            out.push(stamped);
            summary.delivered += 1;
        } else {
            summary.dropped_stale += 1;
        }
    }

    pub fn latest_surface_frame(&self, tab: u64) -> Option<SurfaceFrame> {
        self.surface.latest(&self.fence, tab)
    }

    pub fn current_epoch(&self) -> EngineEpoch {
        self.fence.current()
    }

    pub fn dropped_stale_total(&self) -> u64 {
        self.dropped_stale_total
    }
}

#[cfg(test)]
mod tests;
