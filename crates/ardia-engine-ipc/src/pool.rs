use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use crate::{
    EngineClient, EngineEvent, EngineHost, EngineLaunch, HostConfig, Stamped, TeardownError,
};

#[cfg(any(test, kani))]
mod invariants;
mod keeper;
mod plan;
#[cfg(kani)]
mod proofs;
#[cfg(test)]
mod tests;

use keeper::{LiveEngine, PoolLink, Report};
pub use plan::{EngineLease, PoolConfig, ProfileId, ProfileKey, SessionId};
use plan::{Phase, Plan, PlanInput, Slot, Step};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PoolEvent {
    Started,
    Engine(Stamped<EngineEvent>),
    SurfacesChanged,
    Retired,
    Failed,
    TeardownFailed(TeardownError),
}

pub struct EnginePool {
    plan: Plan,
    slots: Vec<Slot>,
    engines: Vec<LiveEngine>,
    host: HostConfig,
    launch: Box<dyn Fn(ProfileKey) -> EngineLaunch + Send>,
    stopped: (Sender<Report>, Receiver<Report>),
    open: Arc<()>,
    notices: Vec<(EngineLease, PoolEvent)>,
}

impl EnginePool {
    pub fn new(
        config: PoolConfig,
        host: HostConfig,
        launch: impl Fn(ProfileKey) -> EngineLaunch + Send + 'static,
    ) -> Self {
        Self {
            plan: Plan {
                config,
                closing: false,
                next_serial: 1,
            },
            slots: Vec::new(),
            engines: Vec::new(),
            host,
            launch: Box::new(launch),
            stopped: channel(),
            open: Arc::default(),
            notices: Vec::new(),
        }
    }

    pub fn configure(&mut self, now_ms: u64, config: PoolConfig) {
        self.plan.config = config;
        self.settle(now_ms);
    }

    pub fn set_in_use(&mut self, now_ms: u64, profile: ProfileId, in_use: bool) {
        let key = ProfileKey::Regular(profile);
        if !in_use {
            return self.feed(now_ms, PlanInput::Release(key));
        }
        if !self.slots.iter().any(|slot| slot.key == key) {
            self.slots.push(Slot::open(key));
        }
        self.feed(now_ms, PlanInput::Use(key));
    }

    pub fn open_private_session(&mut self) -> SessionId {
        let session = SessionId(self.plan.next_serial);
        self.plan.next_serial = self.plan.next_serial.saturating_add(1);
        self.slots.push(Slot::open(ProfileKey::Private(session)));
        session
    }

    pub fn close_private_session(&mut self, now_ms: u64, session: SessionId) {
        self.feed(now_ms, PlanInput::Release(ProfileKey::Private(session)));
    }

    pub fn demand(&mut self, now_ms: u64, key: ProfileKey) -> bool {
        self.feed(now_ms, PlanInput::Demand(key));
        let mut slots = self.slots.iter().filter(|slot| slot.key == key);
        slots.any(|slot| slot.in_use && (slot.wanted || slot.is_live()))
    }

    pub fn shutdown(&mut self, now_ms: u64) {
        self.feed(now_ms, PlanInput::Shutdown);
    }

    pub fn is_drained(&self) -> bool {
        self.slots.iter().all(|slot| slot.phase == Phase::Cold)
    }

    pub fn client(&mut self, lease: EngineLease) -> Option<&mut EngineClient> {
        let mut engines = self.engines.iter_mut();
        let engine = engines.find(|engine| engine.lease == lease)?;
        Some(&mut engine.client)
    }

    pub fn pump(&mut self, now_ms: u64, out: &mut Vec<(EngineLease, PoolEvent)>, budget: usize) {
        self.settle(now_ms);
        while let Ok((lease, outcome)) = self.stopped.1.try_recv() {
            match outcome {
                Ok(()) => self.feed(now_ms, PlanInput::Stopped(lease)),
                Err(error) => self.notices.push((lease, PoolEvent::TeardownFailed(error))),
            }
        }
        out.append(&mut self.notices);
        let mut events = Vec::new();
        self.engines.retain_mut(|LiveEngine { lease, client, .. }| {
            let summary = client.poll_events(&mut events, budget);
            out.extend(events.drain(..).map(|e| (*lease, PoolEvent::Engine(e))));
            if summary.surface_updated {
                out.push((*lease, PoolEvent::SurfacesChanged));
            }
            if summary.host_gone {
                out.push((*lease, PoolEvent::Failed));
                let failed = PlanInput::Failed(*lease);
                self.plan.apply(&mut self.slots, now_ms, failed);
            }
            !summary.host_gone
        });
    }

    fn feed(&mut self, now_ms: u64, input: PlanInput) {
        self.plan.apply(&mut self.slots, now_ms, input);
        self.settle(now_ms);
    }

    fn settle(&mut self, now_ms: u64) {
        while let Some(step) = self.plan.next_step(&mut self.slots, now_ms) {
            let notice = match step {
                Step::Start(lease) => (lease, self.start(now_ms, lease)),
                Step::Retire(lease) => {
                    self.engines.retain(|engine| engine.lease != lease);
                    (lease, PoolEvent::Retired)
                }
            };
            self.notices.push(notice);
        }
        self.slots
            .retain(|slot| slot.in_use || slot.phase != Phase::Cold);
    }

    fn link(&self) -> PoolLink {
        (self.stopped.0.clone(), Arc::downgrade(&self.open))
    }

    fn start(&mut self, now_ms: u64, lease: EngineLease) -> PoolEvent {
        let launch = (self.launch)(lease.key);
        let host = || EngineHost::start(launch, self.host);
        match keeper::start(lease, self.link(), host) {
            Ok(engine) => {
                self.engines.push(engine);
                PoolEvent::Started
            }
            Err(error) => {
                log::error!("engine ipc: starting an engine host failed: {error}");
                let stopped = PlanInput::Stopped(lease);
                self.plan.apply(&mut self.slots, now_ms, stopped);
                PoolEvent::Failed
            }
        }
    }
}
