use super::*;
use crate::surface::SurfaceHandle;

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Request(TabSet),
    Adopt(EngineEpoch),
    Step(HotSwapInput),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct World {
    pub swap: HotSwap,
    pub now_ms: u64,
    pub live: LiveEngines,
    pub visible: TabSet,
    pub painted: [bool; 3],
}

pub fn tabs(ids: &[u64]) -> TabSet {
    TabSet::new(ids).unwrap_or(TabSet::EMPTY)
}

pub fn surface(epoch: EngineEpoch, tab: u64, size: (u32, u32)) -> HotSwapInput {
    HotSwapInput::Surface(SurfaceFrame {
        epoch,
        tab,
        frame_seq: 1,
        handle: SurfaceHandle::MacOsCaContext {
            context_id: 7,
            width: size.0,
            height: size.1,
            scale_bits: 0,
        },
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LiveEngines(pub [EngineEpoch; 2]);

impl LiveEngines {
    fn of(first: Option<EngineEpoch>, second: Option<EngineEpoch>) -> Self {
        let mut live = Self([EngineEpoch::NONE; 2]);
        for epoch in [first, second].into_iter().flatten() {
            live.start(epoch);
        }
        live
    }

    fn contains(&self, epoch: EngineEpoch) -> bool {
        epoch != EngineEpoch::NONE && (self.0[0] == epoch || self.0[1] == epoch)
    }

    fn start(&mut self, epoch: EngineEpoch) {
        let [newest, oldest] = self.0;
        assert!(epoch != EngineEpoch::NONE && oldest == EngineEpoch::NONE && newest != epoch);
        self.0 = [newest.max(epoch), newest.min(epoch)];
    }

    fn stop(&mut self, epoch: EngineEpoch) {
        let [newest, oldest] = self.0;
        if newest == epoch {
            self.0 = [oldest, EngineEpoch::NONE];
        } else if oldest == epoch {
            self.0 = [newest, EngineEpoch::NONE];
        }
    }
}

impl World {
    pub fn new(config: HotSwapConfig, now_ms: u64) -> Self {
        let active = EngineEpoch(1);
        Self {
            swap: HotSwap::new(config, active),
            now_ms,
            live: LiveEngines::of(Some(active), None),
            visible: TabSet::EMPTY,
            painted: [false; 3],
        }
    }

    fn is_swapping(&self) -> bool {
        matches!(
            self.swap.state,
            HotSwapState::WarmingStandby { .. } | HotSwapState::CutoverPending { .. }
        )
    }

    fn observe(&mut self, input: HotSwapInput) {
        match input {
            HotSwapInput::Lost { epoch } => self.live.stop(epoch),
            HotSwapInput::Visible(tabs) if self.is_swapping() => {
                self.visible = tabs;
                for (tab, painted) in (0..).zip(self.painted.iter_mut()) {
                    *painted &= tabs.contains(tab);
                }
            }
            HotSwapInput::Surface(frame) if !matches!(frame.handle.size(), (0, _) | (_, 0)) => {
                if let HotSwapState::CutoverPending { standby, .. } = self.swap.state
                    && standby == frame.epoch
                {
                    for (tab, painted) in (0..).zip(self.painted.iter_mut()) {
                        *painted |= tab == frame.tab && self.visible.contains(tab);
                    }
                }
            }
            _ => {}
        }
    }

    fn longest_wait_ms(&self) -> u64 {
        let config = &self.swap.config;
        config
            .ready_timeout_ms
            .max(config.surface_timeout_ms)
            .max(config.drain_timeout_ms)
    }

    pub fn is_consistent(&self) -> bool {
        let swap = &self.swap;
        let (active, other) = swap.engines();
        let latest_deadline = self.now_ms.saturating_add(self.longest_wait_ms());
        let (visible, awaiting, phase_holds) = match swap.state {
            HotSwapState::Steady { .. } => (TabSet::EMPTY, TabSet::EMPTY, true),
            HotSwapState::WarmingStandby {
                standby,
                replay_tabs,
                deadline_ms,
                ..
            } => (
                replay_tabs,
                replay_tabs,
                standby == swap.last_issued
                    && active < standby
                    && !swap.active_lost
                    && deadline_ms <= latest_deadline,
            ),
            HotSwapState::CutoverPending {
                standby,
                visible,
                awaiting,
                deadline_ms,
                ..
            } => (
                visible,
                awaiting,
                standby == swap.last_issued
                    && active < standby
                    && !swap.active_lost
                    && !awaiting.is_empty()
                    && deadline_ms <= latest_deadline,
            ),
            HotSwapState::DrainingOld {
                retiring,
                deadline_ms,
                ..
            } => (
                TabSet::EMPTY,
                TabSet::EMPTY,
                retiring < active && deadline_ms <= latest_deadline,
            ),
        };
        let tabs_hold = (0..).zip(self.painted).all(|(tab, painted)| {
            let shown = visible.contains(tab);
            let waits = awaiting.contains(tab);
            self.visible.contains(tab) == shown && painted == (shown && !waits) && (shown || !waits)
        });
        let epochs_hold = active <= swap.last_issued
            && (swap.active_lost || active != EngineEpoch::NONE)
            && other != Some(EngineEpoch::NONE);
        phase_holds
            && tabs_hold
            && epochs_hold
            && self.live == LiveEngines::of((!swap.active_lost).then_some(active), other)
    }

    pub fn apply(&mut self, event: Event) -> HotSwapAction {
        let active = self.swap.active();
        let issued = self.swap.last_issued();
        let overdue = self.swap.is_overdue(self.now_ms);
        let was_steady = matches!(self.swap.state, HotSwapState::Steady { .. });
        let mut may_change_active = false;
        let action = match event {
            Event::Request(tabs) => match self.swap.request(self.now_ms, tabs) {
                Ok(action) => {
                    assert!(was_steady && self.live == LiveEngines::of(Some(active), None));
                    self.visible = tabs;
                    action
                }
                Err(error) => {
                    assert_eq!(error == HotSwapError::AlreadyInProgress, !was_steady);
                    HotSwapAction::None
                }
            },
            Event::Adopt(epoch) => {
                if self.swap.adopt(epoch) {
                    assert!(epoch > issued && !self.live.contains(active));
                    self.live.start(epoch);
                    may_change_active = true;
                }
                HotSwapAction::None
            }
            Event::Step(input) => {
                self.observe(input);
                self.swap.step(self.now_ms, input)
            }
        };
        match action {
            HotSwapAction::None => {}
            HotSwapAction::SpawnStandby(epoch) => {
                assert!(epoch > issued);
                self.live.start(epoch);
            }
            HotSwapAction::ReplayTabs(epoch, tabs) => {
                assert!(!overdue && self.live.contains(epoch) && !tabs.is_empty());
            }
            HotSwapAction::CutOverTo(epoch) => {
                assert!(!overdue);
                assert!(epoch == self.swap.active() && self.live.contains(epoch));
                for (tab, painted) in (0..).zip(self.painted) {
                    assert!(painted || !self.visible.contains(tab));
                }
                may_change_active = true;
            }
            HotSwapAction::KillAndFinish(epoch, outcome) => {
                self.live.stop(epoch);
                may_change_active = matches!(outcome, HotSwapOutcome::Promoted { .. });
                assert_eq!(may_change_active, epoch == active);
                assert!(matches!(self.swap.state, HotSwapState::Steady { .. }));
            }
            HotSwapAction::KillAndRecover(epoch) => {
                assert_eq!(epoch, active);
                self.live.stop(epoch);
            }
        }
        if !self.is_swapping() {
            self.visible = TabSet::EMPTY;
            self.painted = [false; 3];
        }
        assert!(self.swap.active() >= active);
        assert_eq!(self.swap.active() != active, may_change_active);
        assert!(self.is_consistent());
        action
    }

    pub fn settle(&mut self) {
        self.now_ms = self.now_ms.saturating_add(self.longest_wait_ms());
        self.apply(Event::Step(HotSwapInput::Tick));
        assert!(matches!(self.swap.state, HotSwapState::Steady { .. }));
        let left = self.live.0;
        assert!(left[0] == EngineEpoch::NONE || left[0] == self.swap.active());
        assert_eq!(left[1], EngineEpoch::NONE);
    }
}
