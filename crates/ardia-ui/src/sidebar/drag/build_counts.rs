use std::cell::Cell;

thread_local! {
    static CONTEXT_BUILDS: Cell<u64> = const { Cell::new(0) };
    static INCOMING_AIMS: Cell<u64> = const { Cell::new(0) };
    static SELECTION_COPIES: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn context_built() {
    CONTEXT_BUILDS.with(|builds| builds.set(builds.get() + 1));
}

pub(super) fn selection_copied() {
    SELECTION_COPIES.with(|copies| copies.set(copies.get() + 1));
}

pub(super) fn incoming_aimed() {
    INCOMING_AIMS.with(|aims| aims.set(aims.get() + 1));
}

pub(crate) fn incoming_aims() -> u64 {
    INCOMING_AIMS.with(Cell::get)
}

pub(crate) fn drop_context_builds() -> u64 {
    CONTEXT_BUILDS.with(Cell::get)
}

pub(crate) fn selection_copies() -> u64 {
    SELECTION_COPIES.with(Cell::get)
}
