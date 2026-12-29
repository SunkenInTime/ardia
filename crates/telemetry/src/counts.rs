use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::{Map, Value, json};

use crate::consent::{self, Consent, PeriodTally};

pub type Source = Arc<dyn Fn(Option<&Consent>) -> Map<String, Value> + Send + Sync>;

static TALLY: Mutex<PeriodTally<BTreeMap<&'static str, u64>>> =
    Mutex::new(PeriodTally::new(BTreeMap::new()));
static SOURCES: Mutex<Vec<Source>> = Mutex::new(Vec::new());

thread_local! {
    static COUNTING_UNDER: RefCell<Vec<(u64, Option<Consent>)>> = const { RefCell::new(Vec::new()) };
    static NEXT_SCOPE: Cell<u64> = const { Cell::new(0) };
}

struct Restore {
    id: Option<u64>,
    _same_thread: PhantomData<*const ()>,
}

fn pinned(consent: Option<Consent>) -> Restore {
    let id = COUNTING_UNDER
        .try_with(|stack| {
            let id = NEXT_SCOPE
                .try_with(|next| {
                    let id = next.get() + 1;
                    next.set(id);
                    id
                })
                .unwrap_or(0);
            stack.borrow_mut().push((id, consent));
            id
        })
        .ok();
    Restore {
        id,
        _same_thread: PhantomData,
    }
}

impl Drop for Restore {
    fn drop(&mut self) {
        let Some(target) = self.id else {
            return;
        };
        let _ = COUNTING_UNDER.try_with(|stack| {
            let mut stack = stack.borrow_mut();
            if let Some(at) = stack.iter().rposition(|(id, _)| *id == target) {
                stack.remove(at);
            }
        });
    }
}

#[must_use = "counting resumes when this guard drops"]
pub struct CountingNothing {
    _restore: Restore,
}

pub fn counting_nothing() -> CountingNothing {
    CountingNothing {
        _restore: pinned(None),
    }
}

pub fn counting_under<R>(consent: Option<Consent>, run: impl FnOnce() -> R) -> R {
    let _restore = pinned(consent);
    run()
}

#[must_use = "counting returns to the outer consent when this guard drops"]
pub struct CountingScope {
    _restore: Restore,
}

pub fn counting_scope(consent: Option<Consent>) -> CountingScope {
    CountingScope {
        _restore: pinned(consent),
    }
}

pub fn counting_in<F: Future>(
    consent: Option<Consent>,
    future: F,
) -> impl Future<Output = F::Output> {
    let mut future = Box::pin(future);
    std::future::poll_fn(move |cx| counting_under(consent.clone(), || future.as_mut().poll(cx)))
}

pub fn consent_in_scope() -> Option<Consent> {
    match COUNTING_UNDER.try_with(|stack| stack.borrow().last().map(|(_, consent)| consent.clone()))
    {
        Ok(Some(consent)) => consent,
        Ok(None) => consent::consent_now(),
        Err(_) => None,
    }
}

pub fn count(field: &'static str) {
    add(field, 1);
}

pub fn add(field: &'static str, by: u64) {
    add_for(consent_in_scope().as_ref(), field, by);
}

pub fn add_for(consent: Option<&Consent>, field: &'static str, by: u64) {
    if by == 0 {
        return;
    }
    TALLY.lock().count(consent, |tally| {
        *tally.entry(field).or_default() += by;
    });
}

pub fn raise(field: &'static str, to: u64) {
    TALLY.lock().count(consent_in_scope().as_ref(), |tally| {
        let slot = tally.entry(field).or_default();
        *slot = (*slot).max(to);
    });
}

pub fn register_source(
    source: impl Fn(Option<&Consent>) -> Map<String, Value> + Send + Sync + 'static,
) {
    SOURCES.lock().push(Arc::new(source));
}

pub fn drop_counts() {
    TALLY.lock().clear();
    let sources: Vec<Source> = SOURCES.lock().clone();
    for source in sources {
        source(None);
    }
}

pub fn take(consent: Option<&Consent>) -> Map<String, Value> {
    let tally = TALLY.lock().take(consent).unwrap_or_default();
    let sources: Vec<Source> = SOURCES.lock().clone();
    let mut out = Map::new();
    for source in sources {
        for (key, value) in source(consent) {
            out.insert(key, value);
        }
    }
    for (field, n) in tally {
        let merged = out.get(field).and_then(Value::as_u64).unwrap_or(0) + n;
        out.insert(field.to_owned(), json!(merged));
    }
    if consent::still_valid(consent) {
        out
    } else {
        Map::new()
    }
}

pub fn any_nonzero(fields: &Map<String, Value>) -> bool {
    fields.values().any(|value| match value {
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::Bool(flag) => *flag,
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nothing_pinned_here() -> bool {
        COUNTING_UNDER.with(|stack| stack.borrow().is_empty())
    }

    #[test]
    fn a_counting_scope_ends_with_its_closure_and_restores_the_outer_one() {
        let stale = Consent::from_epoch("counts-scope-stale");
        let inside = counting_under(stale.clone(), consent_in_scope);
        assert_eq!(inside, stale);
        assert!(nothing_pinned_here());
        let nested = counting_under(None, || {
            counting_under(stale.clone(), || ());
            consent_in_scope()
        });
        assert_eq!(nested, None);
    }

    #[test]
    fn a_counting_guard_holds_its_consent_until_it_drops() {
        let stale = Consent::from_epoch("counts-guard-stale");
        {
            let _counting = counting_scope(stale.clone());
            assert_eq!(consent_in_scope(), stale);
            {
                let _inner = counting_scope(None);
                assert_eq!(consent_in_scope(), None);
            }
            assert_eq!(consent_in_scope(), stale);
        }
        assert!(nothing_pinned_here());
    }

    #[test]
    fn counting_guards_dropped_out_of_order_leave_the_newest_live_one_in_force() {
        let outer = Consent::from_epoch("counts-order-outer");
        let inner = Consent::from_epoch("counts-order-inner");
        let first = counting_scope(outer);
        let second = counting_scope(inner.clone());
        drop(first);
        assert_eq!(consent_in_scope(), inner);
        drop(second);
        assert!(nothing_pinned_here());
    }

    #[test]
    fn a_future_counts_under_the_token_it_was_given_at_every_poll() {
        let stale = Consent::from_epoch("counts-future-stale");
        let (wake, woken) = futures_lite_channel();
        let mut seen = Vec::new();
        let mut future = std::pin::pin!(counting_in(stale.clone(), async move {
            let first = consent_in_scope();
            woken.await;
            (first, consent_in_scope())
        }));
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        assert!(future.as_mut().poll(&mut cx).is_pending());
        seen.push(nothing_pinned_here());
        wake();
        let std::task::Poll::Ready((first, second)) = future.as_mut().poll(&mut cx) else {
            panic!("the future finishes once woken");
        };
        assert_eq!(first, stale);
        assert_eq!(second, stale);
        assert_eq!(seen, vec![true]);
    }

    fn futures_lite_channel() -> (impl FnOnce(), impl Future<Output = ()>) {
        let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let set = ready.clone();
        let wait = std::future::poll_fn(move |_| {
            if ready.load(std::sync::atomic::Ordering::SeqCst) {
                std::task::Poll::Ready(())
            } else {
                std::task::Poll::Pending
            }
        });
        (
            move || set.store(true, std::sync::atomic::Ordering::SeqCst),
            wait,
        )
    }

    #[test]
    fn counting_and_scope_lookups_during_thread_local_teardown_never_panic() {
        use std::sync::atomic::{AtomicBool, Ordering};

        struct Probe {
            saw_destroyed_counting: Arc<AtomicBool>,
            saw_destroyed_scope: Arc<AtomicBool>,
            panicked: Arc<AtomicBool>,
        }

        impl Drop for Probe {
            fn drop(&mut self) {
                let counting_destroyed = COUNTING_UNDER.try_with(|_| ()).is_err();
                if counting_destroyed {
                    self.saw_destroyed_counting.store(true, Ordering::SeqCst);
                }
                if crate::scope::entered_destroyed_for_test() {
                    self.saw_destroyed_scope.store(true, Ordering::SeqCst);
                }
                let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let current = consent_in_scope();
                    count("tls_teardown_probe");
                    let _ = crate::consent::consent_now();
                    let carried = crate::scope::Carried::here();
                    let _ = carried.run(crate::consent::consent_now);
                    let suppressed = counting_under(None, consent_in_scope);
                    if counting_destroyed {
                        assert_eq!(current, None);
                        assert_eq!(suppressed, None);
                    }
                    let _guard = counting_scope(None);
                }))
                .is_ok();
                if !ok {
                    self.panicked.store(true, Ordering::SeqCst);
                }
            }
        }

        thread_local! {
            static BEFORE: RefCell<Option<Probe>> = const { RefCell::new(None) };
            static AFTER: RefCell<Option<Probe>> = const { RefCell::new(None) };
        }

        let saw_destroyed_counting = Arc::new(AtomicBool::new(false));
        let saw_destroyed_scope = Arc::new(AtomicBool::new(false));
        let panicked = Arc::new(AtomicBool::new(false));

        let c1 = saw_destroyed_counting.clone();
        let s1 = saw_destroyed_scope.clone();
        let p1 = panicked.clone();
        std::thread::spawn(move || {
            BEFORE.with(|slot| {
                *slot.borrow_mut() = Some(Probe {
                    saw_destroyed_counting: c1.clone(),
                    saw_destroyed_scope: s1.clone(),
                    panicked: p1.clone(),
                });
            });
            let _scope = crate::scope::isolated();
            counting_under(None, || {
                let _ = consent_in_scope();
            });
            AFTER.with(|slot| {
                *slot.borrow_mut() = Some(Probe {
                    saw_destroyed_counting: c1,
                    saw_destroyed_scope: s1,
                    panicked: p1,
                });
            });
        })
        .join()
        .unwrap();

        assert!(
            saw_destroyed_counting.load(Ordering::SeqCst),
            "the teardown probe never observed destroyed COUNTING_UNDER"
        );
        assert!(
            saw_destroyed_scope.load(Ordering::SeqCst),
            "the teardown probe never observed destroyed ENTERED"
        );
        assert!(
            !panicked.load(Ordering::SeqCst),
            "telemetry lookups panicked during thread-local teardown"
        );
    }
}
