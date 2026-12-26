use parking_lot::RwLock;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[derive(Clone, Default)]
pub struct WriteGate {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    sealed: AtomicBool,
    writing: RwLock<()>,
}

impl WriteGate {
    pub fn write<R>(&self, work: impl FnOnce() -> R) -> Option<R> {
        if self.sealed() {
            return None;
        }
        let _admitted = self.shared.writing.read();
        if self.sealed() {
            return None;
        }
        Some(work())
    }

    pub fn seal_by(&self, deadline: Instant) -> bool {
        self.shared.sealed.store(true, Ordering::Release);
        self.shared.writing.try_write_until(deadline).is_some()
    }

    pub fn ended(&self) -> bool {
        self.sealed() && self.shared.writing.try_write().is_some()
    }

    pub fn sealed(&self) -> bool {
        self.shared.sealed.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_sealed_gate_runs_no_more_writes() {
        let gate = WriteGate::default();
        assert_eq!(gate.write(|| 1), Some(1));
        assert!(gate.seal_by(Instant::now() + Duration::from_secs(5)));
        let mut ran = false;
        assert_eq!(gate.write(|| ran = true), None);
        assert!(!ran);
    }

    #[test]
    fn sealing_waits_for_a_write_already_admitted_and_says_when_it_outlasts_the_deadline() {
        let gate = WriteGate::default();
        let (admitted, inside) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let writer = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                gate.write(|| {
                    admitted.send(()).unwrap();
                    let _ = released.recv();
                })
            })
        };
        inside.recv().unwrap();
        assert!(
            !gate.seal_by(Instant::now() + Duration::from_millis(50)),
            "a write still running at the deadline means the seal isn't settled"
        );
        assert!(gate.sealed(), "new writes are refused from the first call");
        assert_eq!(gate.write(|| ()), None);
        release.send(()).unwrap();
        assert_eq!(writer.join().unwrap(), Some(()));
        assert!(gate.seal_by(Instant::now() + Duration::from_secs(5)));
    }
}
