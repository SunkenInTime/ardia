use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use serde_json::Value;

use super::env::V3Env;
use super::extensions::ExtensionHost;
use super::extensions_round::{installed_id, now_ms};
use super::journal::{Journal, Pending as JournalPending};

pub type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Pending {
    count: Mutex<usize>,
    idle: Condvar,
}

impl Pending {
    fn finish(&self) {
        let mut count = self.count.lock();
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.idle.notify_all();
        }
    }
}

#[derive(Default)]
enum Door {
    #[default]
    Idle,
    Open(Sender<Job>),
    Stopped,
}

#[derive(Default)]
pub struct Lane {
    door: Mutex<Door>,
    pending: Arc<Pending>,
}

fn run(jobs: &Receiver<Job>, pending: &Pending) {
    for job in jobs.iter() {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
            ardia_telemetry::plugins_v3::failed(ardia_telemetry::plugins_v3::Failure::Teardown);
        }
        pending.finish();
    }
}

impl Lane {
    pub fn new() -> Arc<Lane> {
        Arc::default()
    }

    pub fn push(&self, job: Job) -> bool {
        let mut door = self.door.lock();
        if matches!(*door, Door::Idle) {
            let (send, jobs) = std::sync::mpsc::channel::<Job>();
            let pending = Arc::clone(&self.pending);
            let started = crate::counted::thread_under(
                "ardia-plugins-v3-extensions",
                crate::counted::token(),
                move || run(&jobs, &pending),
            );
            if started.is_err() {
                return false;
            }
            *door = Door::Open(send);
        }
        let Door::Open(sender) = &*door else {
            return false;
        };
        *self.pending.count.lock() += 1;
        let sent = sender.send(job).is_ok();
        if !sent {
            self.pending.finish();
        }
        sent
    }

    pub fn settle(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let mut count = self.pending.count.lock();
        while *count > 0 {
            if self
                .pending
                .idle
                .wait_until(&mut count, deadline)
                .timed_out()
            {
                return false;
            }
        }
        true
    }

    pub fn stop(&self) {
        *self.door.lock() = Door::Stopped;
    }
}

pub const ENGINE_WAIT: Duration = Duration::from_secs(30);
pub const DROPPED: &str = "the engine dropped the request";
pub const TIMED_OUT: &str = "the engine didn't answer in time";

pub struct EnvHost {
    pub env: Arc<dyn V3Env>,
    pub journal: Arc<Mutex<Journal>>,
}

enum Delivery {
    Waiting,
    Answered(Result<Value, String>),
    Dropped,
    TimedOut,
}

struct ReplySlot {
    state: Mutex<Delivery>,
    wake: Condvar,
}

struct PendingReply {
    slot_state: Arc<ReplySlot>,
    journal: Arc<Mutex<Journal>>,
    pending: JournalPending,
    preexisting: BTreeSet<String>,
    tag: Option<u64>,
    answered: bool,
}

impl PendingReply {
    fn deliver(mut self, outcome: Result<Value, String>) {
        self.answered = true;
        let mut state = self.slot_state.state.lock();
        if matches!(*state, Delivery::Waiting) {
            *state = Delivery::Answered(outcome);
            self.slot_state.wake.notify_one();
            return;
        }
        drop(state);
        let landed = outcome.ok().and_then(|reply| installed_id(&reply).ok());
        let mut journal = self.journal.lock();
        match landed {
            Some(id) => {
                let _ = journal.land_late(
                    &self.pending,
                    self.tag,
                    &id,
                    self.preexisting.contains(&id),
                    now_ms(),
                );
            }
            None => {
                let _ = journal.cancel_late(&self.pending, self.tag);
            }
        }
    }
}

impl Drop for PendingReply {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        let mut state = self.slot_state.state.lock();
        if matches!(*state, Delivery::Waiting) {
            *state = Delivery::Dropped;
            self.slot_state.wake.notify_one();
            return;
        }
        drop(state);
        let _ = self.journal.lock().cancel_late(&self.pending, self.tag);
    }
}

impl EnvHost {
    pub(super) fn call_pending_within(
        &self,
        profile: &str,
        service: &str,
        args: Value,
        slot: &JournalPending,
        preexisting: &BTreeSet<String>,
        wait: Duration,
    ) -> Result<Value, String> {
        let tag = self.journal.lock().slot_tag(slot);
        let slot_state = Arc::new(ReplySlot {
            state: Mutex::new(Delivery::Waiting),
            wake: Condvar::new(),
        });
        let pending_reply = PendingReply {
            slot_state: Arc::clone(&slot_state),
            journal: Arc::clone(&self.journal),
            pending: slot.clone(),
            preexisting: preexisting.clone(),
            tag,
            answered: false,
        };
        self.env.engine_call(
            profile,
            service,
            args,
            Box::new(move |outcome| pending_reply.deliver(outcome)),
        );
        let deadline = Instant::now() + wait;
        let mut state = slot_state.state.lock();
        while matches!(*state, Delivery::Waiting) {
            if slot_state.wake.wait_until(&mut state, deadline).timed_out() {
                break;
            }
        }
        match std::mem::replace(&mut *state, Delivery::TimedOut) {
            Delivery::Answered(outcome) => outcome,
            Delivery::Dropped => Err(DROPPED.into()),
            Delivery::Waiting | Delivery::TimedOut => Err(TIMED_OUT.into()),
        }
    }
}

impl ExtensionHost for EnvHost {
    fn profiles(&self) -> Vec<String> {
        self.env.extension_profiles()
    }

    fn call(&self, profile: &str, service: &str, args: Value) -> Result<Value, String> {
        let (reply, answer) = std::sync::mpsc::sync_channel(1);
        self.env.engine_call(
            profile,
            service,
            args,
            Box::new(move |outcome| {
                let _ = reply.send(outcome);
            }),
        );
        match answer.recv_timeout(ENGINE_WAIT) {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(TIMED_OUT.into()),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(DROPPED.into()),
        }
    }

    fn call_pending(
        &self,
        profile: &str,
        service: &str,
        args: Value,
        slot: &JournalPending,
        preexisting: &BTreeSet<String>,
    ) -> Result<Value, String> {
        self.call_pending_within(profile, service, args, slot, preexisting, ENGINE_WAIT)
    }
}
