use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures::channel::oneshot;
use parking_lot::{Mutex, MutexGuard};

use super::super::programs::LinkState;
use super::Manager;

const LOOK_FOR_A_QUIT: Duration = Duration::from_millis(50);

#[derive(Default)]
pub(super) struct Work {
    pending: AtomicUsize,
    pub(super) reads: Reads,
    pub(super) folders: Folders,
    #[cfg(test)]
    pub(super) gave_up_waiting: AtomicBool,
    #[cfg(test)]
    before_waiting: parking_lot::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

pub(super) struct WorkGuard(pub(super) Arc<Manager>);

impl WorkGuard {
    pub(super) fn enter(manager: &Arc<Manager>) -> Self {
        manager.work.pending.fetch_add(1, Ordering::AcqRel);
        WorkGuard(Arc::clone(manager))
    }
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        self.0.work.pending.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Default)]
pub(in super::super) struct Reads(Arc<AtomicUsize>);

pub(in super::super) struct Reading(Arc<AtomicUsize>);

impl Reads {
    pub(super) fn begin(&self) -> Reading {
        self.0.fetch_add(1, Ordering::AcqRel);
        Reading(Arc::clone(&self.0))
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Default)]
pub struct Folders {
    turn: Mutex<()>,
    #[cfg(test)]
    waited: AtomicUsize,
    #[cfg(test)]
    reads_waited: AtomicUsize,
    #[cfg(test)]
    readers: Mutex<Vec<std::thread::ThreadId>>,
}

impl Folders {
    pub fn read<T>(&self, read: impl FnOnce() -> T) -> T {
        let _turn = self.turn.try_lock().unwrap_or_else(|| {
            #[cfg(test)]
            self.reads_waited.fetch_add(1, Ordering::AcqRel);
            self.turn.lock()
        });
        #[cfg(test)]
        self.readers.lock().push(std::thread::current().id());
        read()
    }

    pub fn replace(&self) -> MutexGuard<'_, ()> {
        self.turn.try_lock().unwrap_or_else(|| {
            #[cfg(test)]
            self.waited.fetch_add(1, Ordering::AcqRel);
            self.turn.lock()
        })
    }

    #[cfg(test)]
    pub fn waited(&self) -> usize {
        self.waited.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub fn reads_waited(&self) -> usize {
        self.reads_waited.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub fn is_free(&self) -> bool {
        self.turn.try_lock().is_some()
    }

    #[cfg(test)]
    pub fn read_by(&self, thread: std::thread::ThreadId) -> bool {
        self.readers.lock().contains(&thread)
    }
}

impl Manager {
    pub fn settled(&self) -> bool {
        self.work.pending.load(Ordering::Acquire) == 0
    }

    pub(in super::super) fn folders(&self) -> &Folders {
        &self.work.folders
    }

    pub(in super::super) fn begin_reading(&self) -> Reading {
        self.work.reads.begin()
    }

    pub fn relink_programs_in_background(
        self: &Arc<Self>,
        id: &str,
    ) -> Option<oneshot::Receiver<Result<(), String>>> {
        let relink = self.programs.begin_relink(id)?;
        let (answer, reply) = oneshot::channel();
        let guard = WorkGuard::enter(self);
        let plugin = id.to_owned();
        let spawned = crate::counted::thread_under(
            "ardia-plugins-v3-relink",
            crate::counted::token(),
            move || {
                let guard = guard;
                let worker = &guard.0;
                let outcome = match worker.turn_unless_closing() {
                    None => Err(super::CLOSING.to_owned()),
                    Some(_turn) => match worker.programs.relink(&plugin) {
                        Ok(LinkState::Failed(reason)) | Err(reason) => Err(reason),
                        Ok(_) => Ok(()),
                    },
                };
                drop(relink);
                if let Err(problem) = &outcome {
                    log::debug!("programs for {plugin} weren't relinked: {problem}");
                }
                worker.env.changed();
                let _ = answer.send(outcome);
            },
        );
        if spawned.is_err() {
            log::warn!(target: "ardia_app::plugins::v3", "couldn't start linking a plugin's programs again");
            return None;
        }
        Some(reply)
    }

    pub(super) fn turn_unless_closing(&self) -> Option<MutexGuard<'_, ()>> {
        while !self.closing() {
            #[cfg(test)]
            self.run_before_waiting();
            if let Some(turn) = self.lifecycle.try_lock_for(LOOK_FOR_A_QUIT) {
                return (!self.closing()).then_some(turn);
            }
        }
        None
    }
}

#[cfg(test)]
impl Manager {
    pub(in super::super) fn extension_lane(&self) -> Arc<super::super::lane::Lane> {
        Arc::clone(&self.pillar_shared.lane)
    }

    pub(in super::super) fn reads_plugin_files(&self) -> bool {
        self.work.reads.0.load(Ordering::Acquire) != 0
    }

    pub(in super::super) fn open_watches(&self) -> Vec<Arc<AtomicUsize>> {
        let hot = self.hot.lock().as_ref().and_then(|hot| hot.watcher());
        let watchers = [self.folder_watcher(), hot].into_iter().flatten();
        watchers.map(|watcher| watcher.open_watches()).collect()
    }

    pub(in super::super) fn while_a_plugin_starts<T>(&self, run: impl FnOnce() -> T) -> T {
        let _turn = self.lifecycle.lock();
        run()
    }

    pub(in super::super) fn start_closing(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    pub(in super::super) fn before_waiting(&self, step: impl FnOnce() + Send + 'static) {
        *self.work.before_waiting.lock() = Some(Box::new(step));
    }

    fn run_before_waiting(&self) {
        let step = self.work.before_waiting.lock().take();
        if let Some(step) = step {
            step();
        }
    }

    pub(in super::super) fn gave_up_waiting(&self) -> bool {
        self.work.gave_up_waiting.load(Ordering::Acquire)
    }

    pub(in super::super) fn watch_with(&self, watcher: Arc<crate::folder_watch::FolderWatcher>) {
        *self.folder_watch.lock() = Some(watcher);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Instant;

    use super::*;

    const MOVE: usize = 2;

    fn every_order() -> Vec<Vec<usize>> {
        let mut orders = vec![Vec::new()];
        for _ in 0..6 {
            let longer = |order: &Vec<usize>| {
                let steps = |who: usize| order.iter().filter(|step| **step == who).count();
                let next = (0..=MOVE).filter(|who| steps(*who) < 2);
                next.map(|who| [order.as_slice(), &[who]].concat())
                    .collect::<Vec<_>>()
            };
            orders = orders.iter().flat_map(longer).collect();
        }
        orders
    }

    fn wait_for(what: &str, order: &[usize], done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed().as_secs() < 60, "{what}: {order:?}");
            std::thread::yield_now();
        }
    }

    fn run(order: &[usize]) -> bool {
        let folders = Folders::default();
        let log = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            let (folders, log) = (&folders, &log);
            let go: Vec<_> = (0..=MOVE)
                .map(|who| {
                    let (go, told) = channel::<()>();
                    scope.spawn(move || {
                        let work = || {
                            log.lock().push((who, "in"));
                            told.recv().unwrap();
                            log.lock().push((who, "out"));
                        };
                        told.recv().unwrap();
                        if who == MOVE {
                            let _turn = folders.replace();
                            work();
                        } else {
                            folders.read(work);
                        }
                    });
                    go
                })
                .collect();
            let (mut holder, mut begun, mut logged) = (None, Vec::new(), 0);
            let mut told_to_end = Vec::new();
            for who in order {
                go[*who].send(()).unwrap();
                if begun.contains(who) {
                    told_to_end.push(*who);
                } else {
                    begun.push(*who);
                    if *who == MOVE && holder.is_some() {
                        wait_for("the move never waited", order, || folders.waited() == 1);
                    }
                }
                loop {
                    let moves_on = match holder {
                        Some(inside) => told_to_end.contains(&inside),
                        None => begun.len() * 2 > logged,
                    };
                    if !moves_on {
                        break;
                    }
                    logged += 1;
                    wait_for("nobody got a turn", order, || log.lock().len() >= logged);
                    let (inside, step) = log.lock()[logged - 1];
                    holder = (step == "in").then_some(inside);
                }
            }
        });
        let log = log.into_inner();
        assert_eq!(log.len(), 6, "{order:?}");
        for turn in log.chunks(2) {
            assert_eq!((turn[0].1, turn[1].1), ("in", "out"), "{order:?}: {log:?}");
            assert_eq!(turn[0].0, turn[1].0, "two at once, {order:?}: {log:?}");
        }
        folders.waited() == 1
    }

    #[test]
    fn no_order_of_reads_and_a_move_overlaps_or_leaves_one_waiting() {
        let orders = every_order();
        assert_eq!(orders.len(), 90);
        let waited = orders.iter().filter(|order| run(order)).count();
        assert!(waited > 0 && waited < orders.len(), "{waited} waited");
    }
}
