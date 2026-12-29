use std::cell::Cell;

thread_local! {
    static WRITING_FROM_SYNC: Cell<bool> = const { Cell::new(false) };
    static STARTED_BY_SYNC: Cell<u32> = const { Cell::new(0) };
}

pub fn writing_from_sync() -> bool {
    WRITING_FROM_SYNC.with(Cell::get)
}

pub fn from_sync<T>(write: impl FnOnce() -> T) -> T {
    let before = WRITING_FROM_SYNC.with(|w| w.replace(true));
    let out = write();
    WRITING_FROM_SYNC.with(|w| w.set(before));
    out
}

pub fn sharing_started_by_sync() -> bool {
    STARTED_BY_SYNC.with(Cell::get) > 0
}

pub fn started_by_sync<T>(apply: impl FnOnce() -> T) -> T {
    STARTED_BY_SYNC.with(|s| s.set(s.get() + 1));
    let out = apply();
    STARTED_BY_SYNC.with(|s| s.set(s.get().saturating_sub(1)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_hold_only_inside_their_writes() {
        assert!(!writing_from_sync());
        from_sync(|| {
            assert!(writing_from_sync());
            from_sync(|| assert!(writing_from_sync()));
            assert!(writing_from_sync());
        });
        assert!(!writing_from_sync());
        assert!(!sharing_started_by_sync());
        started_by_sync(|| assert!(sharing_started_by_sync()));
        assert!(!sharing_started_by_sync());
    }
}
