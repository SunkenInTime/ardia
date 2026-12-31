use super::EngineEvent;
use crate::recent::Recent;
use crate::types::{PageScrollAck, ViewToken};

pub(super) const HISTORY: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Arrival {
    Wanted,
    Repeat,
    AfterALoss,
}

#[derive(Default)]
pub(super) struct ScrollAcks {
    pub(super) lost: Recent<ViewToken, bool, HISTORY>,
    pub(super) answered: Recent<ViewToken, (), HISTORY>,
    require_begin: bool,
}

impl ScrollAcks {
    pub(super) fn arrives(&mut self, event: &EngineEvent) -> Arrival {
        let EngineEvent::PageScroll { view, ack, .. } = event else {
            return Arrival::Wanted;
        };
        if *ack == PageScrollAck::Begin {
            self.answered.remove(view);
            if self.require_begin {
                self.lost.insert(*view, false);
            } else {
                self.lost.remove(view);
            }
            return Arrival::Wanted;
        }
        if self.lost.get(view).copied().unwrap_or(self.require_begin) {
            Arrival::AfterALoss
        } else if self.answered.contains_key(view) {
            Arrival::Repeat
        } else {
            Arrival::Wanted
        }
    }

    pub(super) fn queued(&mut self, event: &EngineEvent) {
        if let EngineEvent::PageScroll {
            view,
            ack: PageScrollAck::Update,
            ..
        } = event
        {
            self.answered.insert(*view, ());
        }
    }

    pub(super) fn lost(&mut self, event: &EngineEvent) {
        if let EngineEvent::PageScroll { view, .. } = event {
            self.require_begin |= self.lost.insert(*view, true).is_some();
        }
    }
}
