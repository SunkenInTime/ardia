use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use futures::channel::oneshot::{Receiver, channel};

pub(super) const EXIST: bool = true;

type Answer = Rc<dyn Fn(&str) -> bool>;

thread_local! {
    static REMOVES: RefCell<Option<Answer>> = const { RefCell::new(None) };
}

#[derive(Clone)]
pub(super) struct Stores(Rc<RefCell<BTreeSet<String>>>);

impl Stores {
    pub(super) fn of(keys: &[&str]) -> Self {
        let keys = keys.iter().map(|key| (*key).to_owned());
        Self(Rc::new(RefCell::new(keys.collect())))
    }

    pub(super) fn left(&self) -> Vec<String> {
        self.0.borrow().iter().cloned().collect()
    }

    pub(super) fn answer(&self, frees: impl Fn() -> bool + 'static) {
        let stores = self.clone();
        let removes = move |key: &str| {
            let listed = stores.0.borrow().contains(key);
            !listed || (frees() && stores.0.borrow_mut().remove(key))
        };
        REMOVES.set(Some(Rc::new(removes)));
    }
}

pub(super) fn remove(mut keys: Vec<String>) -> Receiver<Vec<String>> {
    if let Some(removes) = REMOVES.with_borrow(Clone::clone) {
        keys.retain(|key| !removes(key));
    } else {
        keys.clear();
    }
    let (done, left) = channel();
    let _ = done.send(keys);
    left
}

pub(super) fn wait(_: Duration) -> Receiver<()> {
    let (done, waited) = channel();
    let _ = done.send(());
    waited
}
