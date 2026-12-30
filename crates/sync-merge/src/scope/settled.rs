use std::collections::HashMap;

use super::{Adapter, ExtractContext, ScopeState, rebasing};
use crate::Millis;

pub type Inputs = (String, u64);

#[derive(Default)]
pub(super) struct Settled {
    writes: u64,
    last: HashMap<String, Inputs>,
}

impl Settled {
    pub(super) fn count_write(&mut self) {
        self.writes += 1;
    }
}

impl ScopeState {
    pub fn inputs(&self, outside: String) -> Inputs {
        (outside, self.runtime.settled.writes)
    }

    pub fn is_settled(&self, name: &str, inputs: &Option<Inputs>) -> bool {
        inputs.is_some() && self.runtime.settled.last.get(name) == inputs.as_ref()
    }

    pub fn note_settled(&mut self, name: &str, inputs: Option<Inputs>) {
        let last = &mut self.runtime.settled.last;
        last.extend(inputs.map(|inputs| (name.to_owned(), inputs)));
    }

    fn nothing_waits(&self, prefix: &str) -> bool {
        self.joined
            && !self.applying.iter().flatten().any(|b| b.p == prefix)
            && self.outbox.is_empty()
            && self.journal.as_ref().is_none_or(Vec::is_empty)
            && !self.unapplied.iter().any(|key| key.starts_with(prefix))
    }

    pub(super) fn inputs_of(&self, adapter: &dyn Adapter, now: Millis) -> Option<Inputs> {
        if rebasing(self, adapter) || !self.nothing_waits(adapter.prefix()) {
            return None;
        }
        adapter
            .settles_from(&ExtractContext::new(self, now))
            .map(|outside| self.inputs(outside))
    }
}

#[cfg(test)]
#[path = "settled_tests.rs"]
mod tests;
