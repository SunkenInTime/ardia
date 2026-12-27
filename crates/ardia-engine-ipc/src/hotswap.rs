use crate::epoch::EngineEpoch;
use crate::surface::SurfaceFrame;

pub const MAX_VISIBLE_TABS: usize = if cfg!(kani) { 2 } else { 16 };

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabSet {
    ids: [u64; MAX_VISIBLE_TABS],
    len: usize,
}

impl TabSet {
    pub const EMPTY: TabSet = TabSet {
        ids: [0; MAX_VISIBLE_TABS],
        len: 0,
    };

    pub fn new(tabs: &[u64]) -> Option<Self> {
        let mut set = Self::EMPTY;
        set.ids.get_mut(..tabs.len())?.copy_from_slice(tabs);
        set.len = tabs.len();
        Some(set)
    }

    pub fn iter(&self) -> impl Iterator<Item = u64> {
        self.ids.iter().take(self.len).copied()
    }

    pub fn contains(&self, tab: u64) -> bool {
        self.iter().any(|held| held == tab)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn keep(&self, wanted: impl Fn(u64) -> bool) -> TabSet {
        let mut kept = Self::EMPTY;
        let wanted = self.iter().filter(|tab| wanted(*tab));
        for (slot, tab) in kept.ids.iter_mut().zip(wanted) {
            *slot = tab;
            kept.len += 1;
        }
        kept
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HotSwapConfig {
    pub ready_timeout_ms: u64,
    pub surface_timeout_ms: u64,
    pub drain_timeout_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotSwapState {
    Steady {
        active: EngineEpoch,
    },
    WarmingStandby {
        active: EngineEpoch,
        standby: EngineEpoch,
        replay_tabs: TabSet,
        deadline_ms: u64,
    },
    CutoverPending {
        active: EngineEpoch,
        standby: EngineEpoch,
        visible: TabSet,
        awaiting: TabSet,
        deadline_ms: u64,
    },
    DrainingOld {
        active: EngineEpoch,
        retiring: EngineEpoch,
        deadline_ms: u64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotSwapInput {
    Visible(TabSet),
    Ready { epoch: EngineEpoch },
    Surface(SurfaceFrame),
    Lost { epoch: EngineEpoch },
    Cancel,
    Tick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AbortReason {
    StandbyLost,
    TimedOut,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotSwapOutcome {
    Completed,
    Promoted { tabs_replayed: bool },
    Aborted(AbortReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotSwapAction {
    None,
    SpawnStandby(EngineEpoch),
    ReplayTabs(EngineEpoch, TabSet),
    CutOverTo(EngineEpoch),
    KillAndFinish(EngineEpoch, HotSwapOutcome),
    KillAndRecover(EngineEpoch),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotSwapError {
    AlreadyInProgress,
    NoActiveEngine,
    EpochsExhausted,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HotSwap {
    config: HotSwapConfig,
    state: HotSwapState,
    last_issued: EngineEpoch,
    active_lost: bool,
}

impl HotSwap {
    pub fn new(config: HotSwapConfig, active: EngineEpoch) -> Self {
        Self {
            config,
            state: HotSwapState::Steady { active },
            last_issued: active,
            active_lost: active == EngineEpoch::NONE,
        }
    }

    pub fn state(&self) -> HotSwapState {
        self.state
    }

    pub fn last_issued(&self) -> EngineEpoch {
        self.last_issued
    }

    pub fn active(&self) -> EngineEpoch {
        self.engines().0
    }

    pub fn live_epochs(&self) -> [Option<EngineEpoch>; 2] {
        let (active, other) = self.engines();
        [(!self.active_lost).then_some(active), other]
    }

    fn engines(&self) -> (EngineEpoch, Option<EngineEpoch>) {
        match self.state {
            HotSwapState::Steady { active } => (active, None),
            HotSwapState::WarmingStandby {
                active, standby, ..
            }
            | HotSwapState::CutoverPending {
                active, standby, ..
            } => (active, Some(standby)),
            HotSwapState::DrainingOld {
                active, retiring, ..
            } => (active, Some(retiring)),
        }
    }

    pub fn request(&mut self, now_ms: u64, tabs: TabSet) -> Result<HotSwapAction, HotSwapError> {
        let HotSwapState::Steady { active } = self.state else {
            return Err(HotSwapError::AlreadyInProgress);
        };
        if self.active_lost {
            return Err(HotSwapError::NoActiveEngine);
        }
        let issued = self.last_issued.next();
        let standby = issued.ok_or(HotSwapError::EpochsExhausted)?;
        self.last_issued = standby;
        self.state = HotSwapState::WarmingStandby {
            active,
            standby,
            replay_tabs: tabs,
            deadline_ms: now_ms.saturating_add(self.config.ready_timeout_ms),
        };
        Ok(HotSwapAction::SpawnStandby(standby))
    }

    pub fn adopt(&mut self, recovered: EngineEpoch) -> bool {
        match &mut self.state {
            HotSwapState::Steady { active } | HotSwapState::DrainingOld { active, .. }
                if self.active_lost && recovered > self.last_issued =>
            {
                *active = recovered;
            }
            _ => return false,
        }
        self.last_issued = recovered;
        self.active_lost = false;
        true
    }

    pub fn step(&mut self, now_ms: u64, input: HotSwapInput) -> HotSwapAction {
        let (active, other) = self.engines();
        match input {
            HotSwapInput::Lost { epoch } if other == Some(epoch) => {
                self.drop_other(AbortReason::StandbyLost)
            }
            HotSwapInput::Lost { epoch } if epoch == active && !self.active_lost => {
                self.lose_active()
            }
            HotSwapInput::Cancel if !self.is_draining() => self.drop_other(AbortReason::Cancelled),
            _ if self.is_overdue(now_ms) => self.drop_other(AbortReason::TimedOut),
            HotSwapInput::Visible(tabs) => self.show(now_ms, tabs),
            HotSwapInput::Ready { epoch } if other == Some(epoch) => self.ready(now_ms, epoch),
            HotSwapInput::Surface(frame) if other == Some(frame.epoch) => self.paint(now_ms, frame),
            _ => HotSwapAction::None,
        }
    }

    fn is_draining(&self) -> bool {
        matches!(self.state, HotSwapState::DrainingOld { .. })
    }

    fn is_overdue(&self, now_ms: u64) -> bool {
        match self.state {
            HotSwapState::Steady { .. } => false,
            HotSwapState::WarmingStandby { deadline_ms, .. }
            | HotSwapState::CutoverPending { deadline_ms, .. }
            | HotSwapState::DrainingOld { deadline_ms, .. } => now_ms >= deadline_ms,
        }
    }

    fn show(&mut self, now_ms: u64, tabs: TabSet) -> HotSwapAction {
        match &mut self.state {
            HotSwapState::WarmingStandby { replay_tabs, .. } => *replay_tabs = tabs,
            HotSwapState::CutoverPending {
                visible, awaiting, ..
            } => {
                let added = tabs.keep(|tab| !visible.contains(tab));
                *awaiting = tabs.keep(|tab| added.contains(tab) || awaiting.contains(tab));
                *visible = tabs;
                return self.replay_or_cut_over(now_ms, added);
            }
            _ => {}
        }
        HotSwapAction::None
    }

    fn ready(&mut self, now_ms: u64, standby: EngineEpoch) -> HotSwapAction {
        let HotSwapState::WarmingStandby {
            active,
            replay_tabs,
            ..
        } = self.state
        else {
            return HotSwapAction::None;
        };
        self.state = HotSwapState::CutoverPending {
            active,
            standby,
            visible: replay_tabs,
            awaiting: replay_tabs,
            deadline_ms: now_ms.saturating_add(self.config.surface_timeout_ms),
        };
        self.replay_or_cut_over(now_ms, replay_tabs)
    }

    fn paint(&mut self, now_ms: u64, frame: SurfaceFrame) -> HotSwapAction {
        let (width, height) = frame.handle.size();
        if width.min(height) > 0
            && let HotSwapState::CutoverPending { awaiting, .. } = &mut self.state
        {
            *awaiting = awaiting.keep(|tab| tab != frame.tab);
        }
        self.replay_or_cut_over(now_ms, TabSet::EMPTY)
    }

    fn replay_or_cut_over(&mut self, now_ms: u64, replay: TabSet) -> HotSwapAction {
        match self.state {
            HotSwapState::CutoverPending {
                active,
                standby,
                awaiting,
                ..
            } if awaiting.is_empty() => {
                self.state = HotSwapState::DrainingOld {
                    active: standby,
                    retiring: active,
                    deadline_ms: now_ms.saturating_add(self.config.drain_timeout_ms),
                };
                HotSwapAction::CutOverTo(standby)
            }
            HotSwapState::CutoverPending { standby, .. } if !replay.is_empty() => {
                HotSwapAction::ReplayTabs(standby, replay)
            }
            _ => HotSwapAction::None,
        }
    }

    fn lose_active(&mut self) -> HotSwapAction {
        let (active, other) = self.engines();
        let Some(standby) = other.filter(|_| !self.is_draining()) else {
            self.active_lost = true;
            return HotSwapAction::KillAndRecover(active);
        };
        let tabs_replayed = matches!(self.state, HotSwapState::CutoverPending { .. });
        self.state = HotSwapState::Steady { active: standby };
        HotSwapAction::KillAndFinish(active, HotSwapOutcome::Promoted { tabs_replayed })
    }

    fn drop_other(&mut self, reason: AbortReason) -> HotSwapAction {
        let outcome = if self.is_draining() {
            HotSwapOutcome::Completed
        } else {
            HotSwapOutcome::Aborted(reason)
        };
        let (active, Some(other)) = self.engines() else {
            return HotSwapAction::None;
        };
        self.state = HotSwapState::Steady { active };
        HotSwapAction::KillAndFinish(other, outcome)
    }
}

#[cfg(any(test, kani))]
mod model;

#[cfg(kani)]
mod proofs;

#[cfg(test)]
mod tests;
