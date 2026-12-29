use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

use crate::coordinator::AppCoordinator;

const TRY_AGAIN_AFTER: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 5_000 });

#[cfg(test)]
#[derive(Default)]
pub(super) struct Refusals {
    pub(super) threads: usize,
    pub(super) timers: usize,
}

pub(super) async fn run_off_main<T: Send + 'static>(
    coordinator: &AppCoordinator,
    job: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    #[cfg(test)]
    {
        let mut bridge = coordinator.bridge.lock();
        if std::mem::take(&mut bridge.bookmark_sync.fail_next_offload) {
            return None;
        }
    }
    if !coordinator.has_spawner() {
        return Some(job());
    }
    let (tx, rx) = futures::channel::oneshot::channel();
    let slot = Arc::new(Mutex::new(Some((job, tx))));
    while !started(coordinator, &slot) {
        if !waited(coordinator).await {
            log::warn!("[bookmarks] no thread could start for the bookmarks");
            return None;
        }
    }
    rx.await.ok()
}

async fn waited(coordinator: &AppCoordinator) -> bool {
    #[cfg(test)]
    let refused = take_refusal(&mut coordinator.bridge.lock().bookmark_sync.refusals.timers);
    #[cfg(not(test))]
    let refused = false;
    if !refused {
        let slept = crate::counted::sleep_under("bookmark worker", TRY_AGAIN_AFTER).await;
        if slept.is_ok() {
            return true;
        }
    }
    let Some(executor) = coordinator.background_executor.get().cloned() else {
        return false;
    };
    executor.timer(TRY_AGAIN_AFTER).await;
    true
}

#[cfg(test)]
fn take_refusal(left: &mut usize) -> bool {
    let refused = *left > 0;
    *left = left.saturating_sub(1);
    refused
}

type Slot<T, J> = Arc<Mutex<Option<(J, futures::channel::oneshot::Sender<T>)>>>;

fn started<T, J>(coordinator: &AppCoordinator, slot: &Slot<T, J>) -> bool
where
    T: Send + 'static,
    J: FnOnce() -> T + Send + 'static,
{
    #[cfg(test)]
    if take_refusal(&mut coordinator.bridge.lock().bookmark_sync.refusals.threads) {
        return false;
    }
    let (slot, wake) = (Arc::clone(slot), coordinator.weak());
    crate::counted::utility_under("ardia-bookmarks", crate::counted::token(), move || {
        let taken = slot.lock().take();
        if let Some((job, tx)) = taken {
            let _ = tx.send(job());
            if let Some(coordinator) = wake.upgrade() {
                coordinator.wake();
            }
        }
    })
    .is_ok()
}
