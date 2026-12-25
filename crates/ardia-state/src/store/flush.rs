use super::*;

impl BrowserStore {
    pub fn flush(&self, timeout: Duration) -> bool {
        self.flush_within(timeout, false)
    }

    pub fn flush_before_quit(&self, timeout: Duration) -> bool {
        self.flush_within(timeout, true)
    }

    pub(super) fn wait_for_the_writer(
        &self,
        queue: &mut MutexGuard<'_, SaveQueue>,
        deadline: Instant,
    ) -> bool {
        let _hurried = self.persister.as_ref().map(BackgroundThread::hurried);
        self.shared.saved.wait_until(queue, deadline).timed_out()
    }

    fn flush_within(&self, timeout: Duration, with_download_progress: bool) -> bool {
        if self.persister.is_none() {
            return true;
        }
        let deadline = Instant::now() + timeout;
        let mut queue = self.shared.queue.lock();
        if queue.held || queue.abandoned {
            return false;
        }
        if with_download_progress {
            self.shared.promote_download_progress(&mut queue);
        }
        if queue.stopped {
            return !queue.dirty.any() && !queue.saving;
        }
        if !queue.dirty.any() && !queue.saving {
            return true;
        }
        queue.flush_requested += 1;
        let ticket = queue.flush_requested;
        self.shared.wake.notify_one();
        while queue.flush_done < ticket && !queue.abandoned && !queue.stopped {
            if self.wait_for_the_writer(&mut queue, deadline) {
                return !queue.abandoned && queue.flush_succeeded >= ticket;
            }
        }
        !queue.abandoned && queue.flush_succeeded >= ticket
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::pause_next_admitted_rename_in;
    use crate::windows::WindowKind;

    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_millis(30);
    type Wait = fn(&BrowserStore, Duration) -> bool;

    const WAITS: [(&str, Wait); 4] = [
        ("a flush", |store, wait| store.flush(wait)),
        ("a sign-out", |store, wait| store.flush_before_quit(wait)),
        ("a quit", |store, wait| {
            store.save_and_close_by(Instant::now() + wait).succeeded
        }),
        ("giving up", |store, wait| store.abandon_unsaved(wait)),
    ];

    fn waits_now(store: &BrowserStore) -> usize {
        store.persister.as_ref().unwrap().waits_now()
    }

    fn change(store: &BrowserStore) {
        store
            .dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            })
            .unwrap();
        store.flush_soon();
    }

    #[test]
    fn every_wait_for_the_writer_hurries_it_and_lets_go_when_time_runs_out() {
        for (name, wait) in WAITS {
            let dir = tempfile::tempdir().unwrap();
            let (store, _) =
                BrowserStore::open(DataDir::new(dir.path()), LoadOptions::default()).unwrap();
            assert!(store.flush(LONG), "{name}");
            let (reached, resume) = pause_next_admitted_rename_in(dir.path());
            change(&store);
            reached.recv_timeout(LONG).unwrap();
            assert_eq!(waits_now(&store), 0, "{name}: nobody waits yet");
            std::thread::scope(|scope| {
                let waiting = scope.spawn(|| wait(&store, LONG));
                let limit = Instant::now() + LONG;
                while waits_now(&store) == 0 {
                    assert!(
                        Instant::now() < limit && !waiting.is_finished(),
                        "{name} waits without hurrying the writer"
                    );
                    std::thread::yield_now();
                }
                assert!(!wait(&store, SHORT), "{name}: the writer is stuck");
                assert_eq!(waits_now(&store), 1, "{name}: the longer wait goes on");
                resume.send(()).unwrap();
                waiting.join().unwrap();
            });
            assert_eq!(waits_now(&store), 0, "{name}: the writer stays hurried");
        }
    }

    #[test]
    fn a_failed_save_lets_go_of_the_writer() {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) =
            BrowserStore::open(DataDir::new(dir.path()), LoadOptions::default()).unwrap();
        assert!(store.flush(LONG));
        assert!(store.close_files_by(Instant::now() + LONG));
        change(&store);
        assert!(!store.flush_before_quit(LONG));
        assert_eq!(waits_now(&store), 0);
    }
}
