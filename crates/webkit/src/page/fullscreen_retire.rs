#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FullscreenState {
    NotInFullscreen,
    Entering,
    InFullscreen,
    Exiting,
}

impl FullscreenState {
    pub fn from_raw(raw: isize) -> Self {
        match raw {
            0 => Self::NotInFullscreen,
            1 => Self::Entering,
            2 => Self::InFullscreen,
            3 => Self::Exiting,
            _ => Self::InFullscreen,
        }
    }

    pub fn is_active(self) -> bool {
        self != Self::NotInFullscreen
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RetireStage {
    #[default]
    Live,
    WaitingForEnter,
    Exiting {
        retried: bool,
    },
    AwaitingAsyncTeardown,
    TornDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RetireAction {
    None,
    RequestExitAndHold,
    Hold,
    ScheduleTeardown,
    TeardownNow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FullscreenRetire {
    stage: RetireStage,
}

impl FullscreenRetire {
    pub fn is_deferred(self) -> bool {
        matches!(
            self.stage,
            RetireStage::WaitingForEnter
                | RetireStage::Exiting { .. }
                | RetireStage::AwaitingAsyncTeardown
        )
    }

    fn enter_active(&mut self, state: FullscreenState) -> RetireAction {
        match state {
            FullscreenState::NotInFullscreen => {
                self.stage = RetireStage::TornDown;
                RetireAction::TeardownNow
            }
            FullscreenState::Entering => {
                self.stage = RetireStage::WaitingForEnter;
                RetireAction::Hold
            }
            FullscreenState::InFullscreen => {
                self.stage = RetireStage::Exiting { retried: false };
                RetireAction::RequestExitAndHold
            }
            FullscreenState::Exiting => {
                self.stage = RetireStage::Exiting { retried: false };
                RetireAction::Hold
            }
        }
    }

    pub fn begin(&mut self, state: FullscreenState, force: bool) -> RetireAction {
        if self.stage == RetireStage::TornDown {
            return RetireAction::None;
        }
        if force {
            self.stage = RetireStage::TornDown;
            return RetireAction::TeardownNow;
        }
        self.enter_active(state)
    }

    pub fn on_state_change(&mut self, state: FullscreenState) -> RetireAction {
        if !self.is_deferred() {
            return RetireAction::None;
        }
        match (self.stage, state) {
            (RetireStage::AwaitingAsyncTeardown, FullscreenState::NotInFullscreen) => {
                RetireAction::None
            }
            (_, FullscreenState::NotInFullscreen) => {
                self.stage = RetireStage::AwaitingAsyncTeardown;
                RetireAction::ScheduleTeardown
            }
            (
                RetireStage::WaitingForEnter | RetireStage::AwaitingAsyncTeardown,
                FullscreenState::InFullscreen,
            ) => {
                self.stage = RetireStage::Exiting { retried: false };
                RetireAction::RequestExitAndHold
            }
            (RetireStage::AwaitingAsyncTeardown, FullscreenState::Entering) => {
                self.stage = RetireStage::WaitingForEnter;
                RetireAction::None
            }
            (
                RetireStage::WaitingForEnter | RetireStage::AwaitingAsyncTeardown,
                FullscreenState::Exiting,
            ) => {
                self.stage = RetireStage::Exiting { retried: false };
                RetireAction::None
            }
            _ => RetireAction::None,
        }
    }

    pub fn on_scheduled_teardown(&mut self, state: FullscreenState) -> RetireAction {
        if self.stage != RetireStage::AwaitingAsyncTeardown {
            return RetireAction::None;
        }
        self.enter_active(state)
    }

    pub fn on_timeout(&mut self, state: FullscreenState) -> RetireAction {
        if !self.is_deferred() {
            return RetireAction::None;
        }
        if !state.is_active() {
            self.stage = RetireStage::TornDown;
            return RetireAction::TeardownNow;
        }
        match self.stage {
            RetireStage::WaitingForEnter => {
                self.stage = RetireStage::Exiting { retried: true };
                RetireAction::RequestExitAndHold
            }
            RetireStage::Exiting { retried: false } => {
                self.stage = RetireStage::Exiting { retried: true };
                if state == FullscreenState::InFullscreen {
                    RetireAction::RequestExitAndHold
                } else {
                    RetireAction::Hold
                }
            }
            _ => {
                self.stage = RetireStage::TornDown;
                RetireAction::TeardownNow
            }
        }
    }
}

#[cfg(test)]
mod tests;
