use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;

static NEXT_SCOPE: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static CURRENT: Cell<ControlScope> = const { Cell::new(ControlScope::PROCESS) };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ControlScope(u64);

#[must_use = "the scope ends when this guard drops"]
pub struct Entered {
    previous: ControlScope,
}

impl Drop for Entered {
    fn drop(&mut self) {
        CURRENT.with(|current| current.set(self.previous));
    }
}

impl ControlScope {
    pub const PROCESS: Self = Self(0);

    pub fn fresh() -> Self {
        Self(NEXT_SCOPE.fetch_add(1, Ordering::Relaxed))
    }

    pub fn isolated() -> Entered {
        Self::fresh().enter()
    }

    pub fn current() -> Self {
        CURRENT.with(Cell::get)
    }

    pub fn enter(self) -> Entered {
        Entered {
            previous: CURRENT.with(|current| current.replace(self)),
        }
    }

    pub fn run<R>(self, job: impl FnOnce() -> R) -> R {
        let _entered = self.enter();
        job()
    }
}

pub struct PerScope<T> {
    books: Mutex<Option<HashMap<ControlScope, Arc<Mutex<T>>>>>,
}

impl<T: Default> Default for PerScope<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T: Default> PerScope<T> {
    pub const fn new() -> Self {
        Self {
            books: Mutex::new(None),
        }
    }

    pub fn with<R>(&self, run: impl FnOnce(&mut T) -> R) -> R {
        let scope = ControlScope::current();
        let book = {
            let mut books = self.books.lock();
            Arc::clone(
                books
                    .get_or_insert_with(HashMap::new)
                    .entry(scope)
                    .or_insert_with(|| Arc::new(Mutex::new(T::default()))),
            )
        };
        let mut guard = book.lock();
        run(&mut guard)
    }

    pub fn each_scoped<R>(&self, mut run: impl FnMut(ControlScope, &mut T) -> R) -> Vec<R> {
        let entries: Vec<(ControlScope, Arc<Mutex<T>>)> = {
            let mut books = self.books.lock();
            books
                .get_or_insert_with(HashMap::new)
                .iter()
                .map(|(scope, book)| (*scope, Arc::clone(book)))
                .collect()
        };
        entries
            .into_iter()
            .map(|(scope, book)| {
                let mut guard = book.lock();
                run(scope, &mut guard)
            })
            .collect()
    }

    pub fn each<R>(&self, mut run: impl FnMut(&mut T) -> R) -> Vec<R> {
        let entries: Vec<Arc<Mutex<T>>> = {
            let mut books = self.books.lock();
            books
                .get_or_insert_with(HashMap::new)
                .values()
                .cloned()
                .collect()
        };
        entries
            .into_iter()
            .map(|book| {
                let mut guard = book.lock();
                run(&mut guard)
            })
            .collect()
    }
}

#[cfg(feature = "test-hooks")]
static QUEUED_REQUEST: PerScope<Option<(u64, std::sync::mpsc::Sender<()>)>> = PerScope::new();

#[cfg(feature = "test-hooks")]
pub fn watch_queued_request(id: u64) -> std::sync::mpsc::Receiver<()> {
    let (send, queued) = std::sync::mpsc::channel();
    QUEUED_REQUEST.with(|slot| {
        assert!(slot.is_none(), "already watching a request in this scope");
        *slot = Some((id, send));
    });
    queued
}

#[inline]
pub fn request_queued(_id: &serde_json::Value) {
    #[cfg(feature = "test-hooks")]
    QUEUED_REQUEST.with(|slot| {
        if let Some((_, send)) = slot.take_if(|(wanted, _)| Some(*wanted) == _id.as_u64()) {
            let _ = send.send(());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    static COUNTS: PerScope<u32> = PerScope::new();

    #[test]
    fn each_scope_keeps_its_own_book_and_threads_join_only_when_carried() {
        let _outer = ControlScope::isolated();
        COUNTS.with(|n| *n += 1);
        let outer = ControlScope::current();
        {
            let _inner = ControlScope::isolated();
            COUNTS.with(|n| *n += 10);
            assert_eq!(COUNTS.with(|n| *n), 10);
        }
        assert_eq!(ControlScope::current(), outer);
        assert_eq!(COUNTS.with(|n| *n), 1);
        let uncarried = std::thread::spawn(ControlScope::current).join().unwrap();
        assert_eq!(uncarried, ControlScope::PROCESS);
        let carried = std::thread::spawn(move || outer.run(|| COUNTS.with(|n| *n)))
            .join()
            .unwrap();
        assert_eq!(carried, 1);
    }

    #[test]
    fn holding_one_scopes_book_never_blocks_another_scope() {
        let first = ControlScope::fresh();
        let second = ControlScope::fresh();
        let (entered, waiting) = std::sync::mpsc::channel();
        let (release, done) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            first.run(|| {
                COUNTS.with(|n| {
                    *n += 1;
                    let _ = entered.send(());
                    let _ = done.recv();
                });
            });
        });
        waiting.recv().expect("first scope holds its book");
        let (got_tx, got_rx) = std::sync::mpsc::channel();
        let peer = std::thread::spawn(move || {
            let value = second.run(|| {
                COUNTS.with(|n| {
                    *n += 7;
                    *n
                })
            });
            let _ = got_tx.send(value);
        });
        let result = got_rx.recv_timeout(std::time::Duration::from_secs(2));
        let _ = release.send(());
        holder.join().expect("holder");
        peer.join().expect("peer");
        assert_eq!(
            result,
            Ok(7),
            "second scope must not wait on the first scope's book"
        );
    }
}
