#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Idle,
    Provisional,
    HandedOver,
    Dropped,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoppedLoad {
    stage: Stage,
    stopped: bool,
    coming: bool,
}

impl StoppedLoad {
    pub fn allowed(&mut self) {
        self.coming = true;
    }

    pub fn started(&mut self) {
        *self = Self {
            stage: Stage::Provisional,
            ..Self::default()
        };
    }

    pub fn settled(&mut self) -> bool {
        std::mem::take(self).dropped()
    }

    pub fn replaced(&mut self) -> bool {
        let dropped = self.dropped();
        if dropped {
            self.stage = Stage::HandedOver;
        }
        self.stopped = false;
        dropped
    }

    pub fn progress_filled(&mut self) -> bool {
        if self.stage == Stage::Provisional {
            self.stage = Stage::HandedOver;
        }
        self.owes_stop()
    }

    pub fn owes_stop(self) -> bool {
        self.stage == Stage::HandedOver && self.stopped
    }

    pub fn stop_pressed(&mut self) {
        self.stopped = self.stage != Stage::Idle;
    }

    pub fn stop_sent(&mut self, still_loading: bool) -> bool {
        let lost = still_loading && self.owes_stop();
        if lost {
            self.forgotten();
        } else if !still_loading && !self.dropped() {
            self.settled();
        }
        lost
    }

    pub fn forgotten(&mut self) {
        self.stage = Stage::Dropped;
        self.coming = false;
    }

    pub fn unshown(self) -> bool {
        self.coming || matches!(self.stage, Stage::Provisional | Stage::HandedOver)
    }

    pub fn dropped(self) -> bool {
        self.stage == Stage::Dropped
    }
}

pub fn moves_within_page(url: &str, shown: Option<&str>, reloads: bool, sends: bool) -> bool {
    let page = |url: &str| url.split('#').next().unwrap_or_default().to_owned();
    !reloads && !sends && url.contains('#') && shown.is_some_and(|shown| page(shown) == page(url))
}

#[cfg(test)]
mod tests;
