use std::cell::Cell;

thread_local! {
    static CONTEXT_BUILDS: Cell<u64> = const { Cell::new(0) };
    static SELECTION_COPIES: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn context_built() {
    CONTEXT_BUILDS.with(|builds| builds.set(builds.get() + 1));
}

pub(super) fn selection_copied() {
    SELECTION_COPIES.with(|copies| copies.set(copies.get() + 1));
}

pub(crate) fn drop_context_builds() -> u64 {
    CONTEXT_BUILDS.with(Cell::get)
}

pub(crate) fn selection_copies() -> u64 {
    SELECTION_COPIES.with(Cell::get)
}
