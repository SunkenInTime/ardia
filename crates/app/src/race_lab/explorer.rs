use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{Broken, Invariant, Lab, LabOptions, Scenario, explore, release};

type Log = Rc<RefCell<Vec<&'static str>>>;

thread_local! {
    static STARTED: Cell<usize> = const { Cell::new(0) };
    static ENDED: RefCell<Vec<Vec<&'static str>>> = const { RefCell::new(Vec::new()) };
}

fn two_workers() -> (Lab, Log) {
    STARTED.with(|started| started.set(started.get() + 1));
    let lab = Lab::new(LabOptions::default());
    let log = Log::default();
    for name in ["a", "b"] {
        let done = log.clone();
        lab.add_worker(name, move |_| done.borrow_mut().push(name));
    }
    (lab, log)
}

fn breaks_once_b_is_first(_: &Lab, log: &Log, at_end: bool) -> Vec<Broken> {
    let log = log.borrow();
    if at_end {
        ENDED.with(|ended| ended.borrow_mut().push(log.clone()));
    }
    if log.first() == Some(&"b") {
        vec![Broken::new(Invariant::StoreWriteKept, "b came first")]
    } else {
        Vec::new()
    }
}

#[test]
fn explore_ends_every_ordering_once_in_a_lab_of_its_own_and_keeps_the_shortest_trace() {
    let report = explore(&Scenario {
        name: "two workers and an injection",
        start: two_workers,
        injections: vec![("x", |_, log| log.borrow_mut().push("x"))],
        max_injections: 1,
        cancels: false,
        check: breaks_once_b_is_first,
    });
    let ended = ENDED.with(RefCell::take);
    assert_eq!(
        ended,
        [
            vec!["a", "b"],
            vec!["a", "x", "b"],
            vec!["b", "a"],
            vec!["b", "x", "a"],
            vec!["x", "a", "b"],
            vec!["x", "b", "a"],
        ]
    );
    assert_eq!(report.runs, ended.len());
    assert_eq!(STARTED.with(Cell::get), ended.len());
    assert_eq!(report.found.len(), 1);
    assert_eq!(report.found[0].trace, [release("b")]);
}
