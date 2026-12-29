use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Weak};
use std::time::Duration;

use crate::folder_watch::OnChange;

const FIRST_GAP: Duration = Duration::from_secs(1);
const GAP_CEILING: Duration = Duration::from_secs(300);

pub(super) fn coalesced(
    scan: impl Fn() -> bool + Send + Sync + 'static,
) -> Result<OnChange, String> {
    coalesced_with(scan, FIRST_GAP)
}

fn coalesced_with<Scan>(scan: Scan, first_gap: Duration) -> Result<OnChange, String>
where
    Scan: Fn() -> bool + Send + Sync + 'static,
{
    let (send, recv) = std::sync::mpsc::sync_channel::<Weak<Scan>>(1);
    let scan = Arc::new(scan);
    crate::counted::thread_under("ardia-plugin-fs-scan", crate::counted::token(), move || {
        scan_on_changes(&recv, first_gap);
    })
    .map_err(|error| error.to_string())?;
    Ok(Box::new(move |_| {
        let _ = send.try_send(Arc::downgrade(&scan));
    }))
}

fn scan_on_changes(changes: &Receiver<Weak<impl Fn() -> bool>>, first_gap: Duration) {
    let mut next = changes.recv().ok();
    while let Some(weak) = next {
        let mut gap = first_gap;
        next = loop {
            let Some(whole) = weak.upgrade().map(|scan| scan()) else {
                return;
            };
            if whole {
                break changes.recv().ok();
            }
            match changes.recv_timeout(gap) {
                Err(RecvTimeoutError::Timeout) => gap = (gap * 2).min(GAP_CEILING),
                change => break change.ok(),
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use parking_lot::Mutex;

    use super::{coalesced, coalesced_with};

    #[test]
    fn changes_during_a_scan_queue_one_trailing_scan() {
        let (started, scans) = std::sync::mpsc::channel();
        let (release, resume) = std::sync::mpsc::channel();
        let resume = Mutex::new(resume);
        let wait = Duration::from_secs(5);
        let changed = coalesced(move || {
            started.send(()).unwrap();
            resume.lock().recv_timeout(wait).unwrap();
            true
        })
        .unwrap();
        changed(Vec::new());
        scans.recv_timeout(wait).unwrap();
        for _ in 0..1000 {
            changed(Vec::new());
        }
        release.send(()).unwrap();
        scans.recv_timeout(wait).unwrap();
        drop(changed);
        release.send(()).unwrap();
        assert_eq!(
            scans.recv_timeout(wait),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn a_short_read_is_tried_again_without_a_change_until_it_is_whole() {
        let (started, scans) = std::sync::mpsc::channel();
        let wait = Duration::from_secs(5);
        let reads = Mutex::new(vec![true, false, false]);
        let scan = move || {
            let whole = reads.lock().pop().unwrap();
            started.send(whole).unwrap();
            whole
        };
        let changed = coalesced_with(scan, Duration::from_millis(1)).unwrap();
        changed(Vec::new());
        let read = [(); 3].map(|()| scans.recv_timeout(wait).unwrap());
        assert_eq!(read, [false, false, true]);
        drop(changed);
        assert_eq!(
            scans.recv_timeout(wait),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
