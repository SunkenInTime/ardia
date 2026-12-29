#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settled {
    pub finished: bool,
    pub succeeded: bool,
}

impl Settled {
    pub const DONE: Settled = Settled {
        finished: true,
        succeeded: true,
    };
    pub const FAILED: Settled = Settled {
        finished: true,
        succeeded: false,
    };
    pub const RUNNING: Settled = Settled {
        finished: false,
        succeeded: false,
    };

    pub fn of(finished: bool, succeeded: bool) -> Settled {
        Settled {
            finished,
            succeeded: finished && succeeded,
        }
    }

    pub fn and(self, other: Settled) -> Settled {
        Settled {
            finished: self.finished && other.finished,
            succeeded: self.succeeded && other.succeeded,
        }
    }
}
