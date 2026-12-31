use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::counted::Counted;

type Ready = Counted<Box<dyn FnOnce()>>;

#[derive(Clone, Copy, Default)]
enum Phase {
    #[default]
    Open,
    Preparing,
    Waiting(usize),
    Closed,
}

#[derive(Default)]
pub(super) struct StoreExit {
    phase: Cell<Phase>,
    waiting: RefCell<Vec<Ready>>,
}

impl StoreExit {
    pub(super) fn begin(&self, ready: impl FnOnce() + 'static) -> bool {
        let phase = self.phase.get();
        if matches!(phase, Phase::Closed) {
            ready();
            return false;
        }
        self.waiting
            .borrow_mut()
            .push(Counted::new(Box::new(ready)));
        if matches!(phase, Phase::Open) {
            self.phase.set(Phase::Preparing);
            return true;
        }
        false
    }

    pub(super) fn wait_for(&self, stores: usize) {
        if stores > 0 {
            self.phase.set(Phase::Waiting(stores));
            return;
        }
        self.phase.set(Phase::Closed);
        for ready in self.waiting.take() {
            ready.run(|run| run());
        }
    }

    pub(super) fn reply(self: Rc<Self>) -> impl Fn() + 'static {
        let replied = Cell::new(false);
        move || {
            if !replied.replace(true)
                && let Phase::Waiting(left) = self.phase.get()
            {
                self.wait_for(left - 1);
            }
        }
    }

    #[cfg(any(test, feature = "test-hooks"))]
    pub(super) fn pending(&self) -> usize {
        match self.phase.get() {
            Phase::Waiting(left) => left,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_observer_waits_for_every_store_in_any_order() {
        for stores in 0..=4usize {
            for mut order in 0..(1..=stores).product::<usize>() {
                let exit = Rc::new(StoreExit::default());
                let calls = Rc::new(Cell::new(0));
                let observe = || {
                    let calls = calls.clone();
                    exit.begin(move || calls.set(calls.get() + 1))
                };
                assert!(observe());
                assert!(!observe());
                assert_eq!(calls.get(), 0);
                exit.wait_for(stores);
                let mut replies: Vec<_> = (0..stores).map(|_| exit.clone().reply()).collect();
                while !replies.is_empty() {
                    assert_eq!(exit.pending(), replies.len());
                    assert!(!observe());
                    assert_eq!(calls.get(), 0);
                    let next = order % replies.len();
                    order /= replies.len();
                    let reply = replies.remove(next);
                    reply();
                    reply();
                }
                assert_eq!(calls.get(), stores + 2);
                assert!(!observe());
                assert_eq!(calls.get(), stores + 3);
            }
        }
    }

    #[test]
    fn a_ready_callback_can_reenter_shutdown() {
        let exit = Rc::new(StoreExit::default());
        let again = exit.clone();
        let called = Rc::new(Cell::new(false));
        let flag = called.clone();
        assert!(exit.begin(move || {
            assert!(!again.begin(move || flag.set(true)));
        }));
        exit.wait_for(0);
        assert!(called.get());
    }
}
