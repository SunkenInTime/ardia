use std::{
    sync::mpsc::{Receiver, channel},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::Result;
use gpui_util::ResultExt;

pub(crate) struct Early<T> {
    made: Option<Receiver<(Result<T>, Duration)>>,
    maker: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> Early<T> {
    pub(crate) fn start(make: impl FnOnce() -> Result<T> + Send + 'static) -> Option<Self> {
        let (done, made) = channel();
        let maker = std::thread::Builder::new()
            .name("EarlyGraphicsDevice".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let device = make();
                let _ = done.send((device, started.elapsed()));
            })
            .log_err()?;
        Some(Self {
            made: Some(made),
            maker: Some(maker),
        })
    }
}

impl<T> Early<T> {
    pub(crate) fn let_go(&mut self) {
        self.made = None;
    }

    fn take(mut self) -> Option<(Result<T>, Duration)> {
        self.made.take()?.recv().ok()
    }
}

impl<T> Drop for Early<T> {
    fn drop(&mut self) {
        self.let_go();
        if let Some(maker) = self.maker.take()
            && maker.join().is_err()
        {
            log::error!("the early graphics device thread panicked");
        }
    }
}

pub(crate) fn take_or_make<T>(
    early: Option<Early<T>>,
    usable: impl Fn(&T) -> bool,
    make: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let asked = Instant::now();
    match early.and_then(Early::take) {
        Some((Ok(made), took)) if usable(&made) => {
            log::info!(
                "the graphics device took {} ms on its own thread and held the start up for {} ms",
                took.as_millis(),
                asked.elapsed().as_millis()
            );
            Ok(made)
        }
        Some((Err(problem), _)) => {
            log::warn!("the early graphics device failed, so it is made again: {problem:#}");
            make()
        }
        _ => make(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };

    struct SlowDevice {
        started: Receiver<()>,
        hurry: mpsc::Sender<()>,
        finished: Arc<AtomicBool>,
        early: Early<Arc<()>>,
        device: Arc<()>,
    }

    fn slow_device(takes: Duration) -> SlowDevice {
        let (start, started) = mpsc::channel();
        let (hurry, hurried) = mpsc::channel::<()>();
        let finished = Arc::new(AtomicBool::new(false));
        let device = Arc::new(());
        let early = Early::start({
            let finished = finished.clone();
            let device = device.clone();
            move || {
                start.send(())?;
                let _ = hurried.recv_timeout(takes);
                finished.store(true, Ordering::Release);
                Ok(device)
            }
        })
        .unwrap();
        SlowDevice {
            started,
            hurry,
            finished,
            early,
            device,
        }
    }

    #[test]
    fn dropping_it_waits_until_its_thread_is_done() {
        let slow = slow_device(Duration::from_millis(200));
        slow.started.recv().unwrap();
        drop(slow.early);
        assert!(
            slow.finished.load(Ordering::Acquire),
            "a process that ends now would stop the thread inside the graphics driver"
        );
        assert_eq!(Arc::strong_count(&slow.device), 1);
        drop(slow.hurry);
    }

    #[test]
    fn letting_go_waits_for_nothing_and_keeps_no_device() {
        let mut slow = slow_device(Duration::from_secs(60));
        slow.started.recv().unwrap();
        slow.early.let_go();
        assert!(
            !slow.finished.load(Ordering::Acquire),
            "a start without windows isn't held up"
        );
        slow.hurry.send(()).unwrap();
        assert!(take_or_make(Some(slow.early), |_| true, || Ok(Arc::new(()))).is_ok());
        assert_eq!(Arc::strong_count(&slow.device), 1);
    }

    #[test]
    fn the_device_is_made_while_the_caller_is_still_busy() {
        let (made, seen) = mpsc::channel();
        let early = Early::start(move || {
            made.send(std::thread::current().id())?;
            Ok(1)
        });
        let maker = seen.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_ne!(maker, std::thread::current().id());
        assert_eq!(
            take_or_make(early, |_| true, || panic!("made twice")).unwrap(),
            1
        );
    }

    #[test]
    fn a_missing_failed_panicked_or_lost_early_device_is_made_by_the_caller() {
        assert_eq!(take_or_make(None, |_| true, || Ok(2)).unwrap(), 2);
        let failed = Early::<i32>::start(|| anyhow::bail!("no adapter"));
        assert_eq!(take_or_make(failed, |_| true, || Ok(3)).unwrap(), 3);
        let panicked = Early::<i32>::start(|| panic!("driver"));
        assert_eq!(take_or_make(panicked, |_| true, || Ok(4)).unwrap(), 4);
        let lost = Early::start(|| Ok(1));
        assert_eq!(take_or_make(lost, |_| false, || Ok(5)).unwrap(), 5);
        let failed = Early::<i32>::start(|| anyhow::bail!("no adapter"));
        assert!(take_or_make(failed, |_| true, || anyhow::bail!("still none")).is_err());
    }
}
