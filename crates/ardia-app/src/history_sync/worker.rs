use std::sync::Weak;

use ardia_engine::{EngineError, EngineResult};

use crate::coordinator::AppCoordinator;

#[cfg(test)]
thread_local! {
    pub(crate) static HELD_WORK: std::cell::Cell<Option<std::sync::mpsc::Receiver<()>>> = const { std::cell::Cell::new(None) };
    pub(crate) static RUNNING_WORK: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
struct Running;

#[cfg(test)]
impl Running {
    fn begin() -> Self {
        RUNNING_WORK.set(RUNNING_WORK.get() + 1);
        Self
    }
}

#[cfg(test)]
impl Drop for Running {
    fn drop(&mut self) {
        RUNNING_WORK.set(RUNNING_WORK.get() - 1);
    }
}

pub(crate) async fn history_worker<T: Send + 'static>(
    app: &Weak<AppCoordinator>,
    work: impl FnOnce() -> T + Send + 'static,
) -> EngineResult<T> {
    let (send, receive) = futures::channel::oneshot::channel();
    let wake = app.clone();
    #[cfg(test)]
    let (held, _running) = (HELD_WORK.take(), Running::begin());
    crate::counted::utility_under("ardia-history", crate::counted::token(), move || {
        #[cfg(test)]
        if let Some(held) = held {
            let _ = held.recv();
        }
        let _ = send.send(work());
        if let Some(app) = wake.upgrade() {
            app.wake();
        }
    })
    .map_err(|error| EngineError::failed(error.to_string()))?;
    #[cfg(test)]
    if app.upgrade().is_some_and(|app| !app.has_spawner()) {
        return futures::executor::block_on(receive).map_err(|_| EngineError::Cancelled);
    }
    receive.await.map_err(|_| EngineError::Cancelled)
}
