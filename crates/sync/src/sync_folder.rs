use std::collections::HashSet;
use std::ops::Deref;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use state::sync_engine::scope::{FileMeta, Listing, Overview, Transport, TransportError};
use state::sync_engine::{IndexMap, Millis};

use crate::host::QUIT_CHECK;
use crate::vault::access::Access;
use crate::vault::rejected::Rejected;
use crate::vault::{ChainStatus, Vault};

pub(crate) const FOLDER_WAIT_AT_QUIT: Duration = Duration::from_secs(3);
pub(crate) const TIME_TO_SAVE_AT_QUIT: Duration = Duration::from_secs(1);

pub(crate) fn latest_wait(now: Instant, deadline: Instant) -> Instant {
    let left = deadline.saturating_duration_since(now);
    now + (left - TIME_TO_SAVE_AT_QUIT.min(left / 2))
}

#[cfg(test)]
pub(crate) type FolderHook = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct FolderPatience {
    quitting: Arc<AtomicBool>,
    quit_seen: OnceLock<Instant>,
    at_the_latest: Mutex<Option<Instant>>,
    wait: Mutex<Duration>,
    rejected: Arc<Rejected>,
    #[cfg(test)]
    pub(crate) before_access: Mutex<Option<FolderHook>>,
    #[cfg(test)]
    pub(crate) at_change: Mutex<Option<FolderHook>>,
    #[cfg(test)]
    pub(crate) accesses: std::sync::atomic::AtomicUsize,
}

impl FolderPatience {
    pub(crate) fn new(quitting: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            quitting,
            quit_seen: OnceLock::new(),
            at_the_latest: Mutex::default(),
            wait: Mutex::new(FOLDER_WAIT_AT_QUIT),
            rejected: Arc::default(),
            #[cfg(test)]
            before_access: Mutex::default(),
            #[cfg(test)]
            at_change: Mutex::default(),
            #[cfg(test)]
            accesses: Default::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn rejected(&self) -> &Rejected {
        &self.rejected
    }

    #[cfg(test)]
    pub(crate) fn wait_at_quit(&self, wait: Duration) {
        *self.wait.lock() = wait;
    }

    pub(crate) fn quit_by(&self, deadline: Instant) {
        let latest = latest_wait(Instant::now(), deadline);
        let mut known = self.at_the_latest.lock();
        *known = Some(known.map_or(latest, |known| known.min(latest)));
    }

    fn is_over(&self) -> bool {
        if !self.quitting.load(Ordering::Acquire) {
            return false;
        }
        let now = Instant::now();
        let waited = now.saturating_duration_since(*self.quit_seen.get_or_init(|| now));
        waited >= *self.wait.lock() || self.at_the_latest.lock().is_some_and(|at| now >= at)
    }
}

pub(crate) struct SyncFolder {
    vault: Arc<Vault>,
    patience: Arc<FolderPatience>,
}

impl Deref for SyncFolder {
    type Target = Vault;

    fn deref(&self) -> &Vault {
        &self.vault
    }
}

impl SyncFolder {
    pub(crate) fn new(vault: Vault, patience: &Arc<FolderPatience>) -> Self {
        Self {
            vault: Arc::new(vault.remembering(Arc::clone(&patience.rejected))),
            patience: Arc::clone(patience),
        }
    }

    pub(crate) fn chain_tag(&self) -> &str {
        self.vault.chain_tag()
    }

    pub(crate) fn status_unless_quitting(&self) -> Option<ChainStatus> {
        self.unless_quitting(|vault, _| vault.status())
    }

    fn unless_quitting<T: Send + 'static>(
        &self,
        access: impl FnOnce(&Vault, &Access) -> T + Send + 'static,
    ) -> Option<T> {
        if self.patience.is_over() {
            return None;
        }
        let going = Access::default();
        #[cfg(test)]
        let going = going.hooked(self.patience.at_change.lock().clone());
        let going = Arc::new(going);
        let access = Arc::new(Mutex::new(Some(access)));
        let (tell, told) = sync_channel(1);
        let started = telemetry::counted::utility_under(
            "ardia-sync-folder",
            telemetry::counts::consent_in_scope(),
            {
                let access = Arc::clone(&access);
                let going = Arc::clone(&going);
                let vault = Arc::clone(&self.vault);
                #[cfg(test)]
                let refuses = crate::vault::FAIL_WRITES.with(std::cell::Cell::get);
                #[cfg(test)]
                let patience = Arc::clone(&self.patience);
                move || {
                    #[cfg(test)]
                    crate::vault::FAIL_WRITES.with(|flag| flag.set(refuses));
                    #[cfg(test)]
                    {
                        patience.accesses.fetch_add(1, Ordering::SeqCst);
                        let hook = patience.before_access.lock().clone();
                        hook.into_iter().for_each(|hook| hook());
                    }
                    let taken = access.lock().take().filter(|_| !going.is_left());
                    if let Some(access) = taken {
                        let done = catch_unwind(AssertUnwindSafe(|| {
                            ::platform::scheduling::drained(|| access(&vault, &going))
                        }));
                        let _ = tell.send(done);
                    }
                    #[cfg(test)]
                    patience.accesses.fetch_sub(1, Ordering::SeqCst);
                }
            },
        );
        if let Err(problem) = started {
            log::warn!("[sync] the sync folder is used without a thread of its own: {problem}");
            let taken = access.lock().take();
            return taken.map(|access| access(&self.vault, &going));
        }
        loop {
            match told.recv_timeout(QUIT_CHECK) {
                Ok(done) => return Some(done.unwrap_or_else(|crash| resume_unwind(crash))),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) if self.patience.is_over() => {
                    let changing = going.leave();
                    log::warn!(
                        "[sync] the sync folder is too slow, so the quit goes on without it (a change under way: {changing})"
                    );
                    return None;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn listed(&self, scope: &str, known: HashSet<String>) -> Result<Listing, TransportError> {
        let scope = scope.to_owned();
        self.unless_quitting(move |vault, _| vault.read_scope(&scope, &known))
            .unwrap_or(Err(TransportError::Cancelled))
    }
}

impl Transport for SyncFolder {
    fn max_payload_bytes(&self) -> Option<usize> {
        self.vault.max_payload_bytes()
    }

    fn count_oversized(&self, count: u64) {
        self.vault.count_oversized(count);
    }

    fn write(&self, scope: &str, payload: &str) -> Result<String, TransportError> {
        let (scope, payload) = (scope.to_owned(), payload.to_owned());
        self.unless_quitting(move |vault, access| vault.write_while(access, &scope, &payload))
            .unwrap_or(Err(TransportError::Cancelled))
    }

    fn read(&self, scope: &str, known: &[String]) -> Result<Listing, TransportError> {
        self.listed(scope, known.iter().cloned().collect())
    }

    fn read_known(
        &self,
        scope: &str,
        known: &IndexMap<String, FileMeta>,
    ) -> Result<Listing, TransportError> {
        self.listed(scope, known.keys().cloned().collect())
    }

    fn part_bytes(&self) -> u64 {
        self.vault.part_bytes()
    }

    fn removal_wait(&self, usual: Millis) -> Millis {
        self.vault.removal_wait(usual)
    }

    fn overview(&self, scope: &str, known: &[String]) -> Result<Overview, TransportError> {
        let (scope, known) = (scope.to_owned(), known.to_vec());
        self.unless_quitting(move |vault, _| vault.overview(&scope, &known))
            .unwrap_or(Err(TransportError::Cancelled))
    }

    fn overview_known(
        &self,
        scope: &str,
        known: &IndexMap<String, FileMeta>,
    ) -> Result<Overview, TransportError> {
        let known: Vec<String> = known.keys().cloned().collect();
        self.overview(scope, &known)
    }

    fn read_files(
        &self,
        scope: &str,
        ids: &[String],
    ) -> Result<Vec<(String, String)>, TransportError> {
        let (scope, ids) = (scope.to_owned(), ids.to_vec());
        self.unless_quitting(move |vault, _| vault.read_files(&scope, &ids))
            .unwrap_or(Err(TransportError::Cancelled))
    }

    fn remove(&self, scope: &str, ids: &[String]) -> Result<(), TransportError> {
        let (scope, ids) = (scope.to_owned(), ids.to_vec());
        self.unless_quitting(move |vault, access| vault.remove_while(access, &scope, &ids))
            .unwrap_or(Err(TransportError::Cancelled))
    }
}

#[cfg(test)]
#[path = "sync_folder_tests.rs"]
pub(crate) mod tests;
