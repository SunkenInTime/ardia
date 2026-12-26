use std::fs::OpenOptions;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use ardia_ui::host::UpdateChannel;
use ardia_update_core::SHA256_BYTES;
use parking_lot::Mutex;

use crate::net::Transport;
use crate::updater::lifecycle::{Gate, staged_for};
use crate::windows_updates::{Failure, fetch_signed_file};

use crate::platform::update_worker as platform;

pub(crate) use platform::WorkerActivity;

#[cfg(unix)]
#[path = "desktop_update_worker/unix.rs"]
mod permissions;
#[cfg(not(unix))]
#[path = "desktop_update_worker/non_unix.rs"]
mod permissions;

pub(crate) fn prune_entries(
    root: &Path,
    keep: Option<&Path>,
    directories: bool,
    ours: impl Fn(&str) -> bool,
) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let matches = entry.file_name().to_str().is_some_and(&ours);
        let right_kind = entry.file_type().is_ok_and(|kind| {
            if directories {
                kind.is_dir()
            } else {
                kind.is_file()
            }
        });
        if matches && right_kind && !keep.is_some_and(|keep| path == keep) {
            if directories {
                std::fs::remove_dir_all(path).ok();
            } else {
                std::fs::remove_file(path).ok();
            }
        }
    }
}

pub(crate) struct SignedAsset<'a> {
    pub(crate) url: &'a str,
    pub(crate) bytes: u64,
    pub(crate) sha256: &'a [u8; SHA256_BYTES],
    pub(crate) follows_redirects: bool,
}

impl<'a> SignedAsset<'a> {
    pub(crate) fn new(
        url: &'a str,
        bytes: u64,
        sha256: &'a [u8; SHA256_BYTES],
        follows_redirects: bool,
    ) -> Self {
        Self {
            url,
            bytes,
            sha256,
            follows_redirects,
        }
    }
}

pub(crate) fn download_signed(
    transport: &dyn Transport,
    asset: &SignedAsset<'_>,
    partial: &Path,
    destination: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), Failure> {
    let io = |error: std::io::Error| Failure::Download(error.to_string());
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    permissions::restrict_permissions(&mut options);
    let mut file = options.open(partial).map_err(io)?;
    let finished = fetch_signed_file(
        transport,
        asset.follows_redirects,
        asset.url,
        asset.bytes,
        asset.sha256,
        &mut file,
        progress,
    );
    drop(file);
    if let Err(failure) =
        finished.and_then(|()| ardia_fs::placing::rename(partial, destination).map_err(io))
    {
        std::fs::remove_file(partial).ok();
        return Err(failure);
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Check {
    pub(crate) wanted: bool,
    pub(crate) read_until: Option<Instant>,
    pub(crate) undelivered: bool,
    pub(crate) lost: bool,
}

pub(crate) struct WorkerState<R> {
    pub(crate) gate: Gate,
    pub(crate) check: Check,
    pub(crate) ready: Option<(UpdateChannel, R)>,
}

impl<R> Default for WorkerState<R> {
    fn default() -> Self {
        Self {
            gate: Gate::default(),
            check: Check::default(),
            ready: None,
        }
    }
}

struct SettlesOnDrop<R> {
    worker: UpdateWorker<R>,
    session: u64,
}

impl<R> Drop for SettlesOnDrop<R> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.worker.loses(self.session);
        }
    }
}

pub(crate) struct UpdateWorker<R>(pub(crate) Arc<Mutex<WorkerState<R>>>);

impl<R> Clone for UpdateWorker<R> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<R> Default for UpdateWorker<R> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<R> UpdateWorker<R> {
    pub(crate) fn busy(&self) -> bool {
        self.0.lock().gate.active != WorkerActivity::Idle
    }

    pub(crate) fn undelivered(&self) -> bool {
        self.0.lock().check.undelivered
    }

    pub(crate) fn active_session(&self) -> Option<u64> {
        self.0.lock().gate.checking_session()
    }

    pub(crate) fn current_session(&self) -> u64 {
        self.0.lock().gate.session
    }

    pub(crate) fn ready(&self, channel: UpdateChannel) -> Option<R>
    where
        R: Clone,
    {
        staged_for(&self.0.lock().ready, channel)
    }

    pub(crate) fn forget_ready(&self, forget: impl FnOnce(UpdateChannel, &R) -> bool) {
        self.0
            .lock()
            .ready
            .take_if(|(channel, ready)| forget(*channel, ready));
    }

    pub(crate) fn join(&self, read_until: Option<Instant>) -> Option<u64> {
        let mut state = self.0.lock();
        if state.gate.checking_session().is_some() {
            state.check.wanted = true;
            state.check.read_until = state.check.read_until.or(read_until);
        } else if !state.check.undelivered {
            return None;
        }
        Some(state.gate.session)
    }

    pub(crate) fn read_until(&self) -> Option<Instant> {
        self.0.lock().check.read_until
    }

    pub(crate) fn delivers(&self, session: u64) -> bool {
        let mut state = self.0.lock();
        let current = state.gate.session == session;
        if current {
            state.check.undelivered = false;
        }
        current
    }

    pub(crate) fn loses(&self, session: u64) {
        let mut state = self.0.lock();
        state.gate.settle_check(session);
        if state.gate.session == session {
            state.check.undelivered = false;
            state.check.lost = true;
        }
    }

    pub(crate) fn lost(&self) -> bool {
        self.0.lock().check.lost
    }

    pub(crate) fn start_session(
        &self,
        thread: &'static str,
        failure: &'static str,
        run: impl FnOnce(u64) + Send + 'static,
    ) -> Option<u64>
    where
        R: Send + 'static,
    {
        self.start_session_with(failure, run, |job| {
            crate::counted::utility_under(thread, crate::counted::token(), job)
        })
    }

    pub(crate) fn start_session_with(
        &self,
        failure: &'static str,
        run: impl FnOnce(u64) + Send + 'static,
        spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<()>,
    ) -> Option<u64>
    where
        R: Send + 'static,
    {
        let mut state = self.0.lock();
        let session = state.gate.admit_check()?;
        let before = std::mem::take(&mut state.check);
        if let Err(problem) = spawn(Box::new(move || run(session))) {
            state.gate.unspawned_check(session);
            state.check = before;
            drop(state);
            log::warn!("[updater] {failure}: {problem}");
            return None;
        }
        Some(session)
    }

    pub(crate) fn begin<V>(
        &self,
        thread: &'static str,
        failure: &'static str,
        fetch: bool,
        run: impl FnMut(bool) -> V + Send + 'static,
        update: impl FnOnce(&V, &mut Option<(UpdateChannel, R)>) + Send + 'static,
        finish: impl FnOnce(u64, V) + Send + 'static,
    ) -> Option<u64>
    where
        R: Send + 'static,
        V: Send + 'static,
    {
        self.start_session(thread, failure, self.settled(fetch, run, update, finish))
    }

    pub(crate) fn settled<V>(
        &self,
        mut fetch: bool,
        mut run: impl FnMut(bool) -> V + Send + 'static,
        update: impl FnOnce(&V, &mut Option<(UpdateChannel, R)>) + Send + 'static,
        finish: impl FnOnce(u64, V) + Send + 'static,
    ) -> impl FnOnce(u64) + Send + 'static
    where
        R: Send + 'static,
        V: Send + 'static,
    {
        let worker = self.clone();
        move |session| {
            let settles = SettlesOnDrop {
                worker: worker.clone(),
                session,
            };
            let value = loop {
                let value = run(fetch);
                let mut state = worker.0.lock();
                if fetch || !state.check.wanted {
                    state.gate.settle_check(session);
                    state.check.undelivered = fetch;
                    update(&value, &mut state.ready);
                    break value;
                }
                fetch = true;
            };
            drop(settles);
            finish(session, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_here<R: Send + 'static>(
        worker: &UpdateWorker<R>,
        run: impl FnOnce(u64) + Send + 'static,
    ) -> Option<u64> {
        let mut started = None;
        let session = worker.start_session_with("check", run, |job| {
            started = Some(job);
            Ok(())
        });
        if let Some(job) = started {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).ok();
        }
        session
    }

    #[test]
    fn a_check_that_panics_leaves_the_worker_idle_and_its_staged_update_in_place() {
        let worker: UpdateWorker<String> = UpdateWorker::default();
        let staged = worker.settled(
            false,
            |_| "staged".to_owned(),
            |value, slot| *slot = Some((UpdateChannel::Nightly, value.clone())),
            |_, _| {},
        );
        let first = run_here(&worker, staged).expect("first check admitted");
        let panics = worker.settled(
            false,
            |_| -> String { panic!("the check crashed") },
            |_, slot| *slot = None,
            |_, _| unreachable!("a crashed check never finishes"),
        );
        let crashed = run_here(&worker, panics).expect("crashing check admitted");
        assert_ne!(crashed, first);
        assert!(!worker.busy(), "a crashed check must not wedge the worker");
        assert_eq!(worker.active_session(), None);
        assert_eq!(worker.current_session(), crashed);
        assert!(worker.lost());
        assert_eq!(
            worker.ready(UpdateChannel::Nightly).as_deref(),
            Some("staged")
        );
        let next = worker.start_session_with("next", |_| {}, |_| Ok(()));
        assert_eq!(next, Some(crashed.wrapping_add(1)));
        assert!(!worker.lost());
    }

    #[test]
    fn a_click_after_the_answer_was_judged_still_gets_its_package() {
        let worker: UpdateWorker<bool> = UpdateWorker::default();
        let clicking = worker.clone();
        let check = worker.settled(
            false,
            move |fetch| {
                assert!(clicking.join(None).is_some());
                fetch
            },
            |fetched, slot| *slot = Some((UpdateChannel::Stable, *fetched)),
            |_, _| {},
        );
        let session = run_here(&worker, check);
        assert_eq!(worker.ready(UpdateChannel::Stable), Some(true));
        assert_eq!(worker.join(None), session);
        assert!(worker.delivers(session.unwrap()));
        assert_eq!(worker.join(None), None);
    }

    #[test]
    fn failed_session_spawn_restores_previous_session_id() {
        let worker: UpdateWorker<String> = UpdateWorker::default();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let session_a = worker
            .begin(
                "test-check-a",
                "failed to start test check a",
                false,
                |_| "ready".to_owned(),
                |value, slot| *slot = Some((UpdateChannel::Stable, value.clone())),
                move |session, _| {
                    let _ = done_tx.send(session);
                },
            )
            .expect("session A started");
        assert_eq!(done_rx.recv().unwrap(), session_a);
        assert!(!worker.busy());
        assert_eq!(worker.current_session(), session_a);

        let failed = worker.start_session_with(
            "failed to start test check b",
            |_| {},
            |_| Err(std::io::Error::other("thread limit")),
        );
        assert_eq!(failed, None);
        assert!(!worker.busy());
        assert_eq!(worker.active_session(), None);
        assert_eq!(worker.current_session(), session_a);

        let (done_c_tx, done_c_rx) = std::sync::mpsc::channel();
        let session_c = worker
            .begin(
                "test-check-c",
                "failed to start test check c",
                false,
                |_| "ready-c".to_owned(),
                |value, slot| *slot = Some((UpdateChannel::Stable, value.clone())),
                move |session, _| {
                    let _ = done_c_tx.send(session);
                },
            )
            .expect("session C started");
        assert_eq!(done_c_rx.recv().unwrap(), session_c);
        assert_ne!(session_c, session_a);
        assert_eq!(worker.current_session(), session_c);
    }

    #[test]
    fn a_check_that_cannot_start_leaves_the_one_before_it_as_it_was() {
        let worker: UpdateWorker<bool> = UpdateWorker::default();
        let cannot_start = || {
            let failed = worker.start_session_with(
                "no thread",
                |_| unreachable!("the thread never starts"),
                |_| Err(std::io::Error::other("thread limit")),
            );
            assert_eq!(failed, None);
            assert!(!worker.busy());
        };
        cannot_start();
        assert!(!worker.undelivered() && !worker.lost());

        let check = worker.settled(true, |fetch| fetch, |_, _| {}, |_, _| {});
        let session = run_here(&worker, check);
        assert!(worker.undelivered());
        cannot_start();
        assert!(worker.undelivered());
        assert_eq!(
            worker.join(None),
            session,
            "a click still gets the answer that waits to be delivered"
        );
        assert!(worker.delivers(session.unwrap()));
        cannot_start();
        assert_eq!(
            worker.join(None),
            None,
            "a delivered answer stays delivered"
        );

        worker.loses(session.unwrap());
        cannot_start();
        assert!(worker.lost());
    }

    #[test]
    fn nobody_sees_a_check_before_its_thread_has_started() {
        type Meanwhile = fn(&UpdateWorker<bool>, u64) -> Option<u64>;
        let meanwhile: [(Meanwhile, bool); 3] = [
            (|worker, _| worker.join(None), true),
            (
                |worker, session| worker.delivers(session).then_some(session),
                false,
            ),
            (
                |worker, session| {
                    worker.loses(session);
                    worker.lost().then_some(session)
                },
                false,
            ),
        ];
        for (meanwhile, still_waits) in meanwhile {
            let worker: UpdateWorker<bool> = UpdateWorker::default();
            let check = worker.settled(true, |fetch| fetch, |_, _| {}, |_, _| {});
            let session = run_here(&worker, check).expect("a check");
            let mut other = None;
            let failed = worker.start_session_with(
                "no thread",
                |_| unreachable!("the thread never starts"),
                |_| {
                    assert!(
                        worker.0.try_lock().is_none(),
                        "a click could join a check that may never start"
                    );
                    let worker = worker.clone();
                    other = Some(std::thread::spawn(move || meanwhile(&worker, session)));
                    Err(std::io::Error::other("thread limit"))
                },
            );
            assert_eq!(failed, None);
            let seen = other.expect("another thread").join().unwrap();
            assert_eq!(seen, Some(session), "it finds the check before");
            assert_eq!(worker.undelivered(), still_waits);
            assert_eq!(worker.join(None), still_waits.then_some(session));
        }
    }

    #[test]
    fn install_job_preserves_check_session_id_and_blocks_concurrent_checks() {
        let worker: UpdateWorker<String> = UpdateWorker::default();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let session_a = worker
            .begin(
                "test-check-install",
                "failed to start test check",
                false,
                |_| "ready".to_owned(),
                |_, _| {},
                move |session, _| {
                    let _ = done_tx.send(session);
                },
            )
            .expect("session A started");
        assert_eq!(done_rx.recv().unwrap(), session_a);

        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        assert!(
            worker.start("test-install", "failed to start test install", move || {
                let _ = started_tx.send(());
                let _ = release_rx.recv();
            },)
        );
        started_rx.recv().unwrap();
        assert!(worker.busy());
        assert_eq!(worker.active_session(), None);
        assert_eq!(worker.current_session(), session_a);
        assert_eq!(worker.start_session("blocked", "blocked", |_| {}), None);

        let _ = release_tx.send(());
        worker.finish_install();
        assert!(!worker.busy());
        assert_eq!(worker.current_session(), session_a);

        assert!(!worker.start_install_with(
            "failed install spawn",
            || {},
            |_| Err(std::io::Error::other("thread limit")),
        ));
        assert!(!worker.busy());
        assert_eq!(worker.current_session(), session_a);
    }
}
