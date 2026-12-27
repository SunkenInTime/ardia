use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use parking_lot::Mutex;

use super::env::{Guard, V3Env};
use super::extensions::{self, ExtensionHost as _};
use super::lane::{EnvHost, Lane};
use super::pillars::{PROFILE_RETRY, Pillars};
use super::staging::Journal;
use super::suspension::{self, Suspensions};
use super::themes::Themes;
use super::webkit_bridge::WebKitPlan;

static GENERATIONS: AtomicU64 = AtomicU64::new(0);

pub const MAX_RETRY: std::time::Duration = std::time::Duration::from_secs(60);

pub fn retry_delay(attempt: u32) -> std::time::Duration {
    PROFILE_RETRY
        .saturating_mul(1 << attempt.min(5))
        .min(MAX_RETRY)
}

pub fn next_generation() -> u64 {
    GENERATIONS.fetch_add(1, Ordering::AcqRel) + 1
}

pub fn latest_generation() -> u64 {
    GENERATIONS.load(Ordering::Acquire)
}

pub struct Shared {
    pub data_dir: PathBuf,
    pub env: Arc<dyn V3Env>,
    pub themes: Arc<Themes>,
    pub journal: Arc<Mutex<Journal>>,
    pub lane: Arc<Lane>,
    pub suspensions: Arc<Mutex<Suspensions>>,
    safe: AtomicBool,
    pending: Mutex<BTreeSet<String>>,
    live: Mutex<BTreeSet<String>>,
    kept: Mutex<BTreeSet<String>>,
    active: Mutex<BTreeMap<String, Weak<Pillars>>>,
    watch: Mutex<Option<Guard>>,
    profiles_seen: Mutex<Option<String>>,
    cleanups: AtomicU64,
}

pub fn profiles_key(state: &ardia_state::BrowserState) -> String {
    state
        .profile_order
        .iter()
        .filter(|id| !id.is_incognito())
        .map(|id| id.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

impl Shared {
    pub fn new(data_dir: &Path, env: Arc<dyn V3Env>, persist: bool) -> Arc<Shared> {
        let sink_env = Arc::clone(&env);
        let (journal, suspensions) = if persist {
            (Journal::load(data_dir), Suspensions::load(data_dir))
        } else {
            (Journal::in_memory(), Suspensions::in_memory())
        };
        Arc::new(Shared {
            data_dir: data_dir.to_path_buf(),
            themes: Themes::new(Arc::new(
                move |overlay: Option<ardia_theme::plugin_overlay::Overlay>| {
                    sink_env.theme_overlay(overlay)
                },
            )),
            env,
            journal: Arc::new(Mutex::new(journal)),
            lane: Lane::new(),
            suspensions: Arc::new(Mutex::new(suspensions)),
            safe: AtomicBool::new(false),
            pending: Mutex::default(),
            live: Mutex::default(),
            kept: Mutex::default(),
            active: Mutex::default(),
            watch: Mutex::new(None),
            profiles_seen: Mutex::new(None),
            cleanups: AtomicU64::new(0),
        })
    }

    pub fn reconcile_orphans(self: &Arc<Self>, keep: BTreeSet<String>) {
        let live = self.live.lock().clone();
        let orphans: Vec<String> = self
            .journal
            .lock()
            .plugins()
            .into_iter()
            .filter(|plugin| !keep.contains(plugin) && !live.contains(plugin))
            .collect();
        self.pending.lock().extend(orphans);
        self.kept.lock().extend(keep);
        self.watch_profiles();
        self.schedule_cleanup();
    }

    pub fn host(&self) -> EnvHost {
        EnvHost {
            env: Arc::clone(&self.env),
            journal: Arc::clone(&self.journal),
        }
    }

    pub fn claim(&self, plugin: &str) {
        self.live.lock().insert(plugin.to_owned());
        self.pending.lock().remove(plugin);
    }

    pub fn holds(&self, plugin: &str) -> bool {
        self.live.lock().contains(plugin) || self.journal.lock().holds(plugin)
    }

    pub fn activate(&self, pillars: &Arc<Pillars>) {
        self.active
            .lock()
            .insert(pillars.id.clone(), Arc::downgrade(pillars));
    }

    pub fn deactivate(&self, pillars: &Pillars) {
        let mut active = self.active.lock();
        let current = active
            .get(&pillars.id)
            .is_some_and(|known| std::ptr::eq(known.as_ptr(), pillars));
        if current {
            active.remove(&pillars.id);
        }
    }

    pub fn pending(&self) -> BTreeSet<String> {
        self.pending.lock().clone()
    }

    pub fn retire_plugin(self: &Arc<Self>, plugin: &str, generation: u64) {
        self.live.lock().remove(plugin);
        self.kept.lock().remove(plugin);
        self.pending.lock().insert(plugin.to_owned());
        self.themes.clear(plugin);
        self.env.webkit_scripts(
            &super::host::owner_of(plugin),
            WebKitPlan::cleared(generation),
        );
        self.watch_profiles();
        self.schedule_cleanup();
    }

    pub fn set_safe(self: &Arc<Self>, on: bool) {
        self.safe.store(on, Ordering::Release);
        self.watch_profiles();
        self.schedule_suspension();
    }

    pub fn is_safe(&self) -> bool {
        self.safe.load(Ordering::Acquire)
    }

    fn schedule_suspension(self: &Arc<Self>) {
        let shared = Arc::clone(self);
        self.lane
            .push(Box::new(move || shared.reconcile_suspension()));
    }

    fn reconcile_suspension(self: &Arc<Self>) {
        let host = self.host();
        let problems = if self.is_safe() {
            suspension::suspend(&host, &self.journal, &self.suspensions)
        } else {
            suspension::resume(&host, &self.suspensions)
        };
        for problem in &problems {
            log::warn!(target: "ardia_app::plugins::v3", "Safe Mode extensions: {problem}");
        }
    }

    pub fn profiles_changed(self: &Arc<Self>) {
        self.schedule_suspension();
        let active: Vec<Arc<Pillars>> = {
            let mut active = self.active.lock();
            active.retain(|_, known| known.strong_count() > 0);
            active.values().filter_map(Weak::upgrade).collect()
        };
        for pillars in active {
            pillars.rearm();
        }
        if !self.pending.lock().is_empty() {
            self.schedule_cleanup();
        }
    }

    fn watch_profiles(self: &Arc<Self>) {
        let mut slot = self.watch.lock();
        if slot.is_some() {
            return;
        }
        if let Some(state) = self.env.state() {
            *self.profiles_seen.lock() = Some(profiles_key(&state));
        }
        let weak = Arc::downgrade(self);
        *slot = self.env.watch(Box::new(move |state| {
            if let Some(shared) = weak.upgrade() {
                let seen = profiles_key(&state);
                let changed = shared.profiles_seen.lock().replace(seen.clone()) != Some(seen);
                if changed {
                    shared.profiles_changed();
                }
            }
        }));
    }

    fn schedule_cleanup(self: &Arc<Self>) {
        let epoch = self.cleanups.fetch_add(1, Ordering::AcqRel) + 1;
        self.cleanup_round(epoch, 0);
    }

    fn cleanup_round(self: &Arc<Self>, epoch: u64, attempt: u32) {
        let shared = Arc::clone(self);
        self.lane.push(Box::new(move || {
            if shared.cleanups.load(Ordering::Acquire) != epoch || !shared.cleanup_now() {
                return;
            }
            let again = Arc::downgrade(&shared);
            crate::counted::schedule_under(
                "ardia-plugins-v3-orphans",
                retry_delay(attempt),
                move || {
                    if let Some(again) = again.upgrade() {
                        again.cleanup_round(epoch, attempt.saturating_add(1));
                    }
                },
            );
        }));
    }

    pub fn cleanup_now(self: &Arc<Self>) -> bool {
        let host = self.host();
        if host.profiles().is_empty() {
            return true;
        }
        let live = self.live.lock().clone();
        let pending: BTreeSet<String> = self
            .pending
            .lock()
            .iter()
            .filter(|plugin| !live.contains(*plugin))
            .cloned()
            .collect();
        let mut keep: BTreeSet<String> = self.journal.lock().plugins();
        keep.extend(live.iter().cloned());
        keep.extend(self.kept.lock().iter().cloned());
        keep.retain(|plugin| !pending.contains(plugin));
        let done = extensions::reconcile_orphans(&host, &self.journal, &self.data_dir, &keep);
        for problem in done.problems {
            if problem.contains(extensions::PROFILE_NOT_LOADED) {
                log::debug!(target: "ardia_app::plugins::v3", "plugin extension cleanup: {problem}");
            } else {
                log::warn!(target: "ardia_app::plugins::v3", "plugin extension cleanup: {problem}");
            }
        }
        let journal = self.journal.lock();
        let mut pending = self.pending.lock();
        pending.retain(|plugin| !live.contains(plugin) && journal.holds(plugin));
        !pending.is_empty()
    }

    pub fn stop(&self) -> bool {
        self.watch.lock().take();
        self.lane.stop();
        self.lane.settle(Duration::ZERO)
    }
}
