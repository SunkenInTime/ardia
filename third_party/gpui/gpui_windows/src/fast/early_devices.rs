use std::{
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::Result;
use gpui_util::ResultExt;

pub(crate) struct Early<T>(JoinHandle<(Result<T>, Duration)>);

impl<T: Send + 'static> Early<T> {
    pub(crate) fn start(make: impl FnOnce() -> Result<T> + Send + 'static) -> Option<Self> {
        std::thread::Builder::new()
            .name("EarlyGraphicsDevice".to_owned())
            .spawn(move || {
                let started = Instant::now();
                (make(), started.elapsed())
            })
            .log_err()
            .map(Self)
    }
}

pub(crate) fn take_or_make<T>(
    early: Option<Early<T>>,
    usable: impl Fn(&T) -> bool,
    make: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let asked = Instant::now();
    match early.and_then(|early| early.0.join().ok()) {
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
    use std::sync::mpsc;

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
