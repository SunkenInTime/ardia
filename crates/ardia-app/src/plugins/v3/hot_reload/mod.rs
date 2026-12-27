pub mod apply;
pub mod fingerprint;
pub mod loaded;
pub mod plan;
pub mod settle;

#[cfg(test)]
mod recover_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use super::manager::Manager;
use super::manifest::ManifestV3;
use crate::folder_watch::FolderWatcher;
use crate::quit_stops::{Ends, StillRuns, one_that_runs};
use fingerprint::Fingerprint;
use loaded::Loaded;
use plan::Plan;
use settle::Settle;

pub use apply::apply;

pub const QUIET: Duration = Duration::from_millis(20);
pub const LONGEST_WAIT: Duration = Duration::from_millis(250);
pub const WATCH_LATENCY: Duration = Duration::from_millis(5);
pub const BUDGET: Duration = Duration::from_millis(50);
pub const WORKER: &str = "ardia-plugins-v3-hot-reload";
pub const NOT_RUNNING: &str = "it has no page scripts, styles or extensions running";

pub type Scanner = Arc<dyn Fn(&Path) -> Fingerprint + Send + Sync>;

#[derive(Clone, Debug)]
pub struct Tracked {
    pub id: String,
    pub dir: PathBuf,
    pub manifest: Option<ManifestV3>,
}

struct Watched {
    dir: PathBuf,
    shown: Option<String>,
    manifest: Option<ManifestV3>,
    prints: Option<Fingerprint>,
    epoch: u64,
}

impl Watched {
    fn plan(&self, changed: &[String], started: Option<&Started>) -> Plan {
        let mut plan = match &self.manifest {
            Some(manifest) => plan::plan(manifest, changed),
            None => plan::unparsed(changed),
        };
        if let Some(started) = started {
            let module = changed.iter().find(|path| started.loaded.is_module(path));
            if let Some(module) = module.filter(|_| !plan.restarts_runtime()) {
                plan.runtime = true;
                plan.files.push(module.clone());
            }
            plan.manifest |= started.official && !plan.is_empty();
        }
        plan
    }
}

struct Ticket {
    epoch: u64,
    loaded: Option<Loaded>,
}

struct Started {
    loaded: Loaded,
    found: Option<ManifestV3>,
    official: bool,
}

struct State {
    watched: BTreeMap<String, Watched>,
    settle: Settle,
    armed: bool,
    queue: BTreeSet<String>,
    baselines: BTreeSet<String>,
    rewatch: bool,
    sent: Option<Vec<String>>,
    epochs: u64,
    working: bool,
}

enum Job {
    Baseline {
        id: String,
        dir: PathBuf,
        epoch: u64,
    },
    Rewatch,
    Rescan(String),
}

pub struct HotReloader {
    manager: Weak<Manager>,
    watcher: Mutex<Option<Arc<FolderWatcher>>>,
    state: Mutex<State>,
    idle: Condvar,
    stopped: AtomicBool,
    workers: Mutex<Option<(StillRuns, Ends)>>,
    auto: bool,
    scanner: Scanner,
}

fn is_official(manager: &Manager, id: &str, dir: &Path) -> bool {
    dir == manager.official_root().join(id) && manager.owns_official(id)
}

fn shown(dir: &Path) -> String {
    crate::folder_watch::resolved(&dir.to_string_lossy())
}

impl HotReloader {
    pub fn new(manager: &Arc<Manager>) -> Arc<HotReloader> {
        HotReloader::build(
            manager,
            false,
            Arc::new(|dir: &Path| Fingerprint::scan(dir)),
        )
    }

    pub fn build(manager: &Arc<Manager>, auto: bool, scanner: Scanner) -> Arc<HotReloader> {
        Arc::new(HotReloader {
            manager: Arc::downgrade(manager),
            watcher: Mutex::new(None),
            state: Mutex::new(State {
                watched: BTreeMap::new(),
                settle: Settle::new(QUIET, LONGEST_WAIT),
                armed: false,
                queue: BTreeSet::new(),
                baselines: BTreeSet::new(),
                rewatch: false,
                sent: None,
                epochs: 0,
                working: false,
            }),
            idle: Condvar::new(),
            stopped: AtomicBool::new(false),
            workers: Mutex::new(Some(one_that_runs())),
            auto,
            scanner,
        })
    }

    pub fn start(manager: &Arc<Manager>) -> Arc<HotReloader> {
        let me = HotReloader::build(manager, true, Arc::new(|dir: &Path| Fingerprint::scan(dir)));
        let weak = Arc::downgrade(&me);
        let telemetry = ardia_telemetry::scope::Carried::here();
        let watcher = Arc::new(FolderWatcher::with_latency(
            WATCH_LATENCY,
            Box::new(move |roots| {
                if let Some(me) = weak.upgrade() {
                    telemetry.run(|| me.noticed(&roots, Instant::now()));
                }
            }),
        ));
        *me.watcher.lock() = Some(watcher);
        me
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    pub fn track(self: &Arc<Self>, running: Vec<Tracked>) {
        self.track_replacing(running, None);
    }

    pub(super) fn track_replacing(self: &Arc<Self>, running: Vec<Tracked>, replaced: Option<&str>) {
        if self.stopped() {
            return;
        }
        let work = {
            let mut state = self.state.lock();
            let before: Vec<String> = state.watched.keys().cloned().collect();
            let mut next = BTreeMap::new();
            for tracked in running {
                let known = state.watched.remove(&tracked.id).filter(|known| {
                    known.dir == tracked.dir && replaced != Some(tracked.id.as_str())
                });
                let watched = match known {
                    Some(known) => Watched {
                        manifest: tracked.manifest,
                        ..known
                    },
                    None => {
                        state.epochs += 1;
                        state.baselines.insert(tracked.id.clone());
                        Watched {
                            shown: None,
                            dir: tracked.dir,
                            manifest: tracked.manifest,
                            prints: None,
                            epoch: state.epochs,
                        }
                    }
                };
                next.insert(tracked.id, watched);
            }
            let State {
                watched,
                settle,
                queue,
                baselines,
                ..
            } = &mut *state;
            for gone in watched.keys() {
                settle.forget(gone);
                queue.remove(gone);
                baselines.remove(gone);
            }
            let reshaped = !before.iter().eq(next.keys());
            state.watched = next;
            state.rewatch |= reshaped;
            let wanted = state.rewatch || !state.baselines.is_empty();
            wanted && !std::mem::replace(&mut state.working, true)
        };
        if work {
            self.spawn_worker();
        }
    }

    #[cfg(test)]
    pub fn idle(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let mut state = self.state.lock();
        while state.working {
            if self.idle.wait_until(&mut state, deadline).timed_out() {
                return false;
            }
        }
        true
    }

    pub fn tracked(&self) -> Vec<String> {
        self.state.lock().watched.keys().cloned().collect()
    }

    pub fn owner_of(&self, root: &str) -> Option<String> {
        self.state
            .lock()
            .watched
            .iter()
            .find(|(_, watched)| {
                watched
                    .shown
                    .as_deref()
                    .is_some_and(|shown| crate::folder_watch::touches(root, shown))
            })
            .map(|(id, _)| id.clone())
    }

    pub fn noticed(self: &Arc<Self>, roots: &[String], now: Instant) {
        if self.stopped() {
            return;
        }
        let wait = {
            let mut state = self.state.lock();
            let ids: Vec<String> = state
                .watched
                .iter()
                .filter(|(_, watched)| {
                    watched.shown.as_deref().is_some_and(|shown| {
                        roots
                            .iter()
                            .any(|root| crate::folder_watch::touches(root, shown))
                    })
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                state.settle.note(id, now);
            }
            if ids.is_empty() || state.armed || !self.auto {
                return;
            }
            state.armed = true;
            state.settle.next_check(now).unwrap_or(QUIET)
        };
        self.arm(wait);
    }

    fn arm(self: &Arc<Self>, wait: Duration) {
        let me = Arc::clone(self);
        let armed = crate::counted::schedule_under(WORKER, wait, move || {
            me.settle(Instant::now());
        });
        if !armed {
            self.state.lock().armed = false;
        }
    }

    pub fn rescan(&self, id: &str) -> Option<Plan> {
        self.rescan_with_epoch(id).map(|(_, plan)| plan)
    }

    fn rescan_with_epoch(&self, id: &str) -> Option<(Ticket, Plan)> {
        let (dir, epoch) = {
            let state = self.state.lock();
            let watched = state.watched.get(id)?;
            (watched.dir.clone(), watched.epoch)
        };
        let fresh = self.in_turn(id, &dir, || (self.scanner)(dir.as_path()));
        let started = self.started(id, &dir);
        if self.stopped() {
            return None;
        }
        let mut state = self.state.lock();
        let watched = state
            .watched
            .get_mut(id)
            .filter(|watched| watched.epoch == epoch)?;
        let older = watched.prints.replace(fresh)?;
        let changed = watched.prints.as_ref()?.changed_since(&older);
        let plan = watched.plan(&changed, started.as_ref());
        let loaded = started.map(|started| started.loaded);
        (!plan.is_empty()).then_some((Ticket { epoch, loaded }, plan))
    }

    fn baseline(&self, id: &str, dir: &Path, epoch: u64) {
        let seen = self.in_turn(id, dir, || shown(dir));
        {
            let mut state = self.state.lock();
            let Some(watched) = state
                .watched
                .get_mut(id)
                .filter(|watched| watched.epoch == epoch)
            else {
                return;
            };
            watched.shown = Some(seen);
        }
        self.rewatch();
        let (prints, started, missed) = self.in_turn(id, dir, || {
            let prints = (self.scanner)(dir);
            let started = self.started(id, dir);
            let missed = started
                .as_ref()
                .map(|started| self.missed(id, dir, started));
            (prints, started, missed.unwrap_or_default())
        });
        let plan = {
            let mut state = self.state.lock();
            let Some(watched) = state
                .watched
                .get_mut(id)
                .filter(|watched| watched.epoch == epoch)
            else {
                return;
            };
            watched.prints = Some(prints);
            watched.plan(&missed, started.as_ref())
        };
        if !plan.is_empty() {
            let loaded = started.map(|started| started.loaded);
            self.dispatch(id, Ticket { epoch, loaded }, &plan);
        }
    }

    fn started(&self, id: &str, dir: &Path) -> Option<Started> {
        let manager = self.manager.upgrade().filter(|_| !self.stopped())?;
        let (loaded, found) = manager.loaded(id)?;
        Some(Started {
            loaded,
            found,
            official: is_official(&manager, id, dir),
        })
    }

    fn missed(&self, id: &str, dir: &Path, started: &Started) -> Vec<String> {
        let pillars = self
            .manager
            .upgrade()
            .and_then(|manager| manager.pillars(id));
        if let Some(pillars) = pillars.filter(|_| !started.official)
            && started.loaded.may_have_missed(dir, pillars.manifest())
        {
            pillars.schedule_sync();
        }
        let loaded = &started.loaded;
        let mut changed = loaded.changed_since(id, dir, started.found.as_ref());
        if started.official {
            changed.extend(loaded.changed_since_its_check(dir));
            changed.sort();
            changed.dedup();
        }
        changed
    }

    fn in_turn<T>(&self, id: &str, dir: &Path, read: impl FnOnce() -> T) -> T {
        let ours = |manager: &Arc<Manager>| is_official(manager, id, dir);
        match self.manager.upgrade().filter(ours) {
            Some(manager) => manager.folders().read(read),
            None => read(),
        }
    }

    fn rewatch(&self) {
        let paths: Vec<String> = {
            let mut state = self.state.lock();
            let paths: Vec<String> = state
                .watched
                .values()
                .filter_map(|watched| watched.shown.clone())
                .collect();
            if state.sent.as_ref() == Some(&paths) {
                return;
            }
            state.sent = Some(paths.clone());
            paths
        };
        let watch = || {
            if let Some(watcher) = self.watcher.lock().as_ref() {
                watcher.watch(paths);
            }
        };
        match self.manager.upgrade() {
            Some(manager) => manager.folders().read(watch),
            None => watch(),
        }
    }

    pub fn settle(self: &Arc<Self>, now: Instant) -> Vec<(String, Plan)> {
        if self.stopped() {
            return Vec::new();
        }
        let (due, again, work) = {
            let mut state = self.state.lock();
            let due = state.settle.due(now);
            let again = state.settle.next_check(now).filter(|_| self.auto);
            state.armed = again.is_some();
            let mut work = false;
            if self.auto && !due.is_empty() {
                state.queue.extend(due.iter().cloned());
                work = !std::mem::replace(&mut state.working, true);
            }
            (due, again, work)
        };
        if let Some(wait) = again {
            self.arm(wait);
        }
        if self.auto {
            if work {
                self.spawn_worker();
            }
            return Vec::new();
        }
        due.into_iter()
            .filter_map(|id| self.rescan(&id).map(|plan| (id, plan)))
            .collect()
    }

    fn no_worker_runs(&self) {
        self.state.lock().working = false;
        self.idle.notify_all();
    }

    fn spawn_worker(self: &Arc<Self>) {
        let workers = self.workers.lock();
        let running = workers.as_ref().map(|(running, _)| running.clone());
        drop(workers);
        let Some(running) = running else {
            self.no_worker_runs();
            return;
        };
        let me = Arc::clone(self);
        let reading = self
            .manager
            .upgrade()
            .map(|manager| manager.begin_reading());
        let spawned = crate::counted::thread_under(WORKER, crate::counted::token(), move || {
            let _running = running;
            let _reading = reading;
            me.drain();
        });
        if spawned.is_err() {
            self.no_worker_runs();
            log::warn!(target: "ardia_app::plugins::v3", "couldn't start a hot reload");
        }
    }

    fn next_job(&self) -> Option<Job> {
        let mut state = self.state.lock();
        if !self.stopped() {
            while let Some(id) = state.baselines.pop_first() {
                if let Some(watched) = state.watched.get(&id) {
                    let (dir, epoch) = (watched.dir.clone(), watched.epoch);
                    return Some(Job::Baseline { id, dir, epoch });
                }
            }
            if std::mem::take(&mut state.rewatch) {
                return Some(Job::Rewatch);
            }
            if let Some(id) = state.queue.pop_first() {
                return Some(Job::Rescan(id));
            }
        }
        state.working = false;
        self.idle.notify_all();
        None
    }

    fn drain(&self) {
        while let Some(job) = self.next_job() {
            if catch_unwind(AssertUnwindSafe(|| self.run(job))).is_err() {
                log::error!(target: "ardia_app::plugins::v3", "a hot reload crashed; the next one goes on");
            }
        }
    }

    fn run(&self, job: Job) {
        match job {
            Job::Baseline { id, dir, epoch } => self.baseline(&id, &dir, epoch),
            Job::Rewatch => self.rewatch(),
            Job::Rescan(id) => {
                if let Some((ticket, plan)) = self.rescan_with_epoch(&id) {
                    self.dispatch(&id, ticket, &plan);
                }
            }
        }
    }

    fn dispatch(&self, id: &str, ticket: Ticket, plan: &Plan) {
        let Some(manager) = self.manager.upgrade().filter(|_| !self.stopped()) else {
            return;
        };
        let same_start = || {
            let now = manager.loaded(id).map(|(loaded, _)| loaded);
            now.zip(ticket.loaded.as_ref())
                .is_none_or(|(now, then)| now.is_the_same_start(then))
        };
        let same_watch = || {
            let state = self.state.lock();
            let watched = state.watched.get(id);
            watched.is_some_and(|watched| watched.epoch == ticket.epoch)
        };
        let Some(outcome) = manager
            .apply_hot_reload_if(id, plan, || !self.stopped() && same_watch() && same_start())
        else {
            return;
        };
        match outcome {
            Ok(()) => {
                log::info!(target: "ardia_app::plugins::v3", "{id} hot-reloaded {} file(s)", plan.files.len())
            }
            Err(problem) => {
                log::warn!(target: "ardia_app::plugins::v3", "{id} didn't hot-reload: {problem}")
            }
        }
    }

    #[cfg(test)]
    pub(super) fn watcher(&self) -> Option<Arc<FolderWatcher>> {
        self.watcher.lock().clone()
    }

    pub fn working(&self) -> bool {
        self.state.lock().working
    }

    pub fn reload_nothing_more(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    pub(super) fn start_no_more_workers(&self) -> Option<Ends> {
        self.workers.lock().take().map(|(_, ends)| ends)
    }

    pub fn stop(&self) -> bool {
        self.reload_nothing_more();
        let watcher = self.watcher.lock().take();
        let ended = watcher.is_none_or(|watcher| watcher.stop());
        let mut state = self.state.lock();
        state.watched.clear();
        state.queue.clear();
        state.baselines.clear();
        state.settle = Settle::new(QUIET, LONGEST_WAIT);
        state.armed = false;
        ended
    }
}
