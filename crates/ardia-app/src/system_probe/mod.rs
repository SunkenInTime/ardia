use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[cfg(any(test, windows))]
pub(crate) mod windows_login;

pub use crate::platform::system_probe::{
    app_version, is_default_browser, login_item, login_item_supported, make_default_browser,
    set_open_at_login, settings_can_change_system,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginItem {
    Enabled,
    RequiresApproval,
    NotFound,
    NotRegistered,
}

impl LoginItem {
    pub fn from_status(status: isize) -> Self {
        match status {
            1 => LoginItem::Enabled,
            2 => LoginItem::RequiresApproval,
            3 => LoginItem::NotFound,
            _ => LoginItem::NotRegistered,
        }
    }

    pub fn shown_on(self) -> bool {
        matches!(self, LoginItem::Enabled | LoginItem::RequiresApproval)
    }
}

type Waiter = (bool, Box<dyn FnOnce() + Send>);

pub struct ProbeCache<T> {
    known: parking_lot::Mutex<Option<(T, Instant)>>,
    refreshing: AtomicBool,
    generation: AtomicU64,
    waiting: parking_lot::Mutex<Vec<Waiter>>,
    fresh_for: Duration,
}

impl<T: Copy + PartialEq + Send + 'static> ProbeCache<T> {
    pub const fn new(fresh_for: Duration) -> Self {
        Self {
            known: parking_lot::const_mutex(None),
            refreshing: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            waiting: parking_lot::const_mutex(Vec::new()),
            fresh_for,
        }
    }

    pub fn get(&'static self, probe: fn() -> T, on_change: impl FnOnce() + Send + 'static) -> T {
        let known = *self.known.lock();
        match known {
            Some((value, at)) => {
                if at.elapsed() >= self.fresh_for {
                    self.refresh_in_background(probe, on_change, false);
                }
                value
            }
            None => {
                let value = probe();
                self.store(value);
                value
            }
        }
    }

    pub fn peek(
        &'static self,
        probe: fn() -> T,
        on_change: impl FnOnce() + Send + 'static,
    ) -> Option<T> {
        let known = *self.known.lock();
        match known {
            Some((value, at)) => {
                if at.elapsed() >= self.fresh_for {
                    self.refresh_in_background(probe, on_change, false);
                }
                Some(value)
            }
            None => {
                self.refresh_in_background(probe, on_change, true);
                None
            }
        }
    }

    pub fn prewarm(&'static self, probe: fn() -> T) {
        if self.known.lock().is_none() {
            self.refresh_in_background(probe, || {}, false);
        }
    }

    pub fn prewarm_with(
        &'static self,
        probe: fn() -> T,
        on_ready: impl FnOnce(T) + Send + 'static,
    ) {
        if let Some((value, _)) = *self.known.lock() {
            on_ready(value);
            return;
        }
        self.refresh_in_background(
            probe,
            move || {
                if let Some((value, _)) = *self.known.lock() {
                    on_ready(value);
                }
            },
            true,
        );
    }

    #[cfg(test)]
    fn forget(&self) {
        let mut known = self.known.lock();
        self.generation.fetch_add(1, Ordering::AcqRel);
        *known = None;
    }

    pub fn reprobe(&self, probe: impl FnOnce() -> T) -> T {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let value = probe();
        let mut known = self.known.lock();
        if self
            .generation
            .compare_exchange(
                generation,
                generation + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            Self::replace(&mut known, value);
        }
        value
    }

    fn store(&self, value: T) -> bool {
        let mut known = self.known.lock();
        Self::replace(&mut known, value)
    }

    fn store_if_current(&self, value: T, generation: u64) -> bool {
        let mut known = self.known.lock();
        if self.generation.load(Ordering::Acquire) != generation {
            return false;
        }
        Self::replace(&mut known, value)
    }

    fn replace(known: &mut Option<(T, Instant)>, value: T) -> bool {
        let changed = known.is_none_or(|(old, _)| old != value);
        *known = Some((value, Instant::now()));
        changed
    }

    fn refresh_in_background(
        &'static self,
        probe: fn() -> T,
        on_change: impl FnOnce() + Send + 'static,
        seen_cold: bool,
    ) {
        {
            let cold = seen_cold || self.known.lock().is_none();
            let mut waiting = self.waiting.lock();
            waiting.push((cold, Box::new(on_change)));
            if self.refreshing.swap(true, Ordering::AcqRel) {
                return;
            }
        }
        let generation = self.generation.load(Ordering::Acquire);
        let carried = crate::counted::carried();
        let spawned = std::thread::Builder::new()
            .name("ardia-system-probe".into())
            .spawn(move || {
                let _counting = carried.enter();
                let value = {
                    let _claim = crate::if_it_crashes::IfItCrashes(|| self.give_up());
                    probe()
                };
                let changed = self.store_if_current(value, generation);
                let stale = self.generation.load(Ordering::Acquire) != generation;
                let waiters = {
                    let mut waiting = self.waiting.lock();
                    self.refreshing.store(false, Ordering::Release);
                    std::mem::take(&mut *waiting)
                };
                for (cold, waiter) in waiters {
                    if changed || stale || cold {
                        waiter();
                    }
                }
            });
        if spawned.is_err() {
            self.give_up();
        }
    }

    fn give_up(&self) {
        let mut waiting = self.waiting.lock();
        self.refreshing.store(false, Ordering::Release);
        let never_told = std::mem::take(&mut *waiting);
        drop(waiting);
        drop(never_told);
    }
}

const LOGIN_ITEM_FRESH_FOR: Duration = Duration::from_secs(2);

static LOGIN_ITEM: ProbeCache<LoginItem> = ProbeCache::new(LOGIN_ITEM_FRESH_FOR);
static SCRATCH_INSTANCE: AtomicBool = AtomicBool::new(false);

pub fn note_instance(scratch: bool) {
    SCRATCH_INSTANCE.store(scratch, Ordering::Relaxed);
}

pub fn login_item_isolated(scratch: bool, data_dir_env: Option<&OsStr>) -> bool {
    scratch || data_dir_env.is_some_and(|dir| !dir.is_empty())
}

pub(crate) fn is_login_item_isolated() -> bool {
    login_item_isolated(
        SCRATCH_INSTANCE.load(Ordering::Relaxed),
        std::env::var_os(ardia_state::persistence::DATA_DIR_ENV).as_deref(),
    )
}

pub fn cached_login_item(on_change: impl FnOnce() + Send + 'static) -> Option<LoginItem> {
    if !login_item_supported() {
        return None;
    }
    LOGIN_ITEM.peek(login_item, on_change)
}

pub fn prewarm_login_item() {
    if !login_item_supported() {
        return;
    }
    LOGIN_ITEM.prewarm(login_item);
}

pub fn reprobe_login_item() -> LoginItem {
    LOGIN_ITEM.reprobe(login_item)
}

pub fn set_open_at_login_now(enabled: bool) -> bool {
    let ok = set_open_at_login(enabled);
    reprobe_login_item();
    ok
}

const DEFAULT_BROWSER_FRESH_FOR: Duration = Duration::from_secs(2);

static DEFAULT_BROWSER: ProbeCache<Option<bool>> = ProbeCache::new(DEFAULT_BROWSER_FRESH_FOR);

fn default_browser_status() -> Option<bool> {
    settings_can_change_system().then(is_default_browser)
}

pub fn cached_default_browser(on_change: impl FnOnce() + Send + 'static) -> Option<bool> {
    DEFAULT_BROWSER
        .peek(default_browser_status, on_change)
        .flatten()
}

pub fn prewarm_default_browser_then(on_ready: impl FnOnce(bool) + Send + 'static) {
    DEFAULT_BROWSER.prewarm_with(default_browser_status, move |status| {
        if let Some(is_default) = status {
            on_ready(is_default);
        }
    });
}

pub fn reprobe_default_browser() -> bool {
    reprobe_default_browser_status().unwrap_or(false)
}

pub(crate) fn reprobe_default_browser_status() -> Option<bool> {
    DEFAULT_BROWSER.reprobe(default_browser_status)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub fn default_browser_probed() -> bool {
    DEFAULT_BROWSER.known.lock().is_some()
}

#[cfg(test)]
pub fn login_item_probed() -> bool {
    LOGIN_ITEM.known.lock().is_some()
}
