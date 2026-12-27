#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProfileId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SessionId(pub(super) u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProfileKey {
    Regular(ProfileId),
    Private(SessionId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EngineLease {
    pub key: ProfileKey,
    pub(super) serial: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolConfig {
    pub max_live_engines: usize,
    pub idle_evict_after_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Phase {
    Cold,
    Live(EngineLease),
    Stopping(EngineLease),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PlanInput {
    Use(ProfileKey),
    Release(ProfileKey),
    Demand(ProfileKey),
    Failed(EngineLease),
    Stopped(EngineLease),
    Shutdown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Start(EngineLease),
    Retire(EngineLease),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Slot {
    pub(super) key: ProfileKey,
    pub(super) in_use: bool,
    pub(super) wanted: bool,
    pub(super) idle_since_ms: u64,
    pub(super) phase: Phase,
}

impl Slot {
    pub(super) fn open(key: ProfileKey) -> Self {
        Self {
            key,
            in_use: true,
            wanted: false,
            idle_since_ms: 0,
            phase: Phase::Cold,
        }
    }

    pub(super) fn is_live(&self) -> bool {
        matches!(self.phase, Phase::Live(_))
    }

    pub(super) fn starts_next(&self) -> bool {
        self.wanted && self.phase == Phase::Cold
    }

    pub(super) fn lease(&self) -> Option<EngineLease> {
        match self.phase {
            Phase::Cold => None,
            Phase::Live(lease) | Phase::Stopping(lease) => Some(lease),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Plan {
    pub(super) config: PoolConfig,
    pub(super) closing: bool,
    pub(super) next_serial: u64,
}

impl Plan {
    pub(super) fn apply(&mut self, slots: &mut [Slot], now_ms: u64, input: PlanInput) {
        use PlanInput::{Demand, Failed, Release, Shutdown, Stopped, Use};
        self.closing |= input == Shutdown;
        for slot in slots {
            match input {
                Use(key) if slot.key == key => slot.in_use |= matches!(key, ProfileKey::Regular(_)),
                Release(key) if slot.key == key && slot.in_use => {
                    slot.in_use = false;
                    slot.wanted = false;
                    slot.idle_since_ms = now_ms;
                }
                Demand(key) if slot.key == key => {
                    slot.wanted = slot.in_use && !self.closing && !slot.is_live();
                }
                Failed(lease) if slot.phase == Phase::Live(lease) => {
                    slot.phase = Phase::Stopping(lease);
                }
                Stopped(lease) if slot.lease() == Some(lease) => slot.phase = Phase::Cold,
                Shutdown => slot.wanted = false,
                Use(_) | Release(_) | Demand(_) | Failed(_) | Stopped(_) => {}
            }
        }
    }

    pub(super) fn next_step(&mut self, slots: &mut [Slot], now_ms: u64) -> Option<Step> {
        let needs_engine = |slot: &&Slot| slot.is_live() || slot.starts_next();
        let over_cap = slots.iter().filter(needs_engine).count() > self.config.max_live_engines;
        let due = |slot: &Slot| slot.is_live() && self.is_due(slot, now_ms);
        let retiring = match slots.iter().position(due) {
            Some(index) => slots.get_mut(index),
            None if over_cap => slots
                .iter_mut()
                .filter(|slot| slot.is_live() && !slot.in_use)
                .min_by_key(|slot| slot.idle_since_ms),
            None => None,
        };
        if let Some(slot) = retiring {
            let lease = slot.lease()?;
            slot.phase = Phase::Stopping(lease);
            return Some(Step::Retire(lease));
        }
        let next = slots.iter_mut().find(|slot| slot.starts_next())?;
        let (key, serial) = (next.key, self.next_serial);
        let lease = EngineLease { key, serial };
        self.next_serial = serial.checked_add(1)?;
        next.wanted = false;
        next.phase = Phase::Live(lease);
        Some(Step::Start(lease))
    }

    pub(super) fn is_due(&self, slot: &Slot, now_ms: u64) -> bool {
        let idle_ms = now_ms.saturating_sub(slot.idle_since_ms);
        let idle_too_long = (self.config.idle_evict_after_ms).is_some_and(|after| idle_ms >= after);
        let session_closed = matches!(slot.key, ProfileKey::Private(_));
        self.closing || !slot.in_use && (session_closed || idle_too_long)
    }
}
