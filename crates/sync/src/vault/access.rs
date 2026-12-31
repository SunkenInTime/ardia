use std::sync::atomic::{AtomicU8, Ordering};

const LEFT: u8 = 1;
const CHANGING: u8 = 2;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("the sync folder is no longer waited for")]
pub(crate) struct Left;

impl From<Left> for std::io::Error {
    fn from(left: Left) -> Self {
        Self::other(left)
    }
}

#[derive(Default)]
pub(crate) struct Access {
    state: AtomicU8,
    #[cfg(test)]
    pause: Option<crate::sync_folder::FolderHook>,
}

impl Access {
    #[cfg(test)]
    pub(crate) fn hooked(mut self, hook: Option<crate::sync_folder::FolderHook>) -> Self {
        self.pause = hook;
        self
    }

    pub(crate) fn change<T, E: From<Left>>(
        &self,
        change: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.may_pause();
        self.state
            .compare_exchange(0, CHANGING, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| Left)?;
        let changed = change();
        self.state.fetch_and(!CHANGING, Ordering::Release);
        self.may_pause();
        changed
    }

    fn may_pause(&self) {
        #[cfg(test)]
        self.pause.iter().for_each(|hook| hook());
    }

    pub(crate) fn leave(&self) -> bool {
        self.state.fetch_or(LEFT, Ordering::AcqRel) & CHANGING != 0
    }

    pub(crate) fn is_left(&self) -> bool {
        let left = self.state.load(Ordering::Acquire) & LEFT != 0;
        self.may_pause();
        left
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Moment {
        Before(usize),
        During(usize),
        After(usize),
    }

    #[test]
    fn whenever_an_access_is_left_no_later_change_begins() {
        for changes in 0..=4 {
            let moments = (0..changes)
                .flat_map(|n| [Moment::Before(n), Moment::During(n), Moment::After(n)])
                .chain([Moment::After(changes)]);
            for left_at in moments {
                let access = Access::default();
                let told = RefCell::new(None);
                let at = |moment| {
                    if moment == left_at {
                        assert!(told.borrow_mut().replace(access.leave()).is_none());
                    }
                };
                let mut done = Vec::new();
                for n in 0..changes {
                    at(Moment::Before(n));
                    let was_left = told.borrow().is_some();
                    let changed = access.change(|| {
                        at(Moment::During(n));
                        done.push(n);
                        Ok::<_, Left>(n)
                    });
                    assert_eq!(changed, if was_left { Err(Left) } else { Ok(n) });
                    at(Moment::After(n));
                }
                at(Moment::After(changes));
                let (begun, under_way) = match left_at {
                    Moment::Before(n) => (n, false),
                    Moment::During(n) => (n + 1, true),
                    Moment::After(n) => ((n + 1).min(changes), false),
                };
                let case = format!("{left_at:?} of {changes}");
                assert_eq!(done, (0..begun).collect::<Vec<_>>(), "{case}");
                assert_eq!(told.into_inner(), Some(under_way), "{case}");
                assert!(access.is_left(), "{case}");
            }
        }
    }

    #[test]
    fn a_change_and_a_leave_at_the_same_time_agree_on_who_was_first() {
        for _ in 0..2_000 {
            let access = Access::default();
            let began = std::sync::atomic::AtomicBool::new(false);
            let start = std::sync::Barrier::new(2);
            let refused = std::thread::scope(|scope| {
                let changing = scope.spawn(|| {
                    start.wait();
                    let change = || {
                        began.store(true, Ordering::SeqCst);
                        Ok::<_, Left>(())
                    };
                    access.change(change).is_err()
                });
                start.wait();
                let under_way = access.leave();
                let refused = changing.join().unwrap();
                assert!(!(refused && under_way));
                refused
            });
            assert_eq!(began.into_inner(), !refused);
        }
    }
}
