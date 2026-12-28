use std::cell::Cell;
use std::collections::HashMap;

use ardia_state::TabId;

use super::{PLACES, RowPlace};

thread_local! {
    static REVISION: Cell<u64> = const { Cell::new(0) };
}

pub fn places_revision() -> u64 {
    REVISION.get()
}

pub(super) fn with_places_mut<R>(
    change: impl FnOnce(&mut HashMap<(String, TabId), RowPlace>) -> R,
) -> R {
    REVISION.set(REVISION.get() + 1);
    PLACES.with_borrow_mut(change)
}
