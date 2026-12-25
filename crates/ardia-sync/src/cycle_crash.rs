use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ardia_state::sync_api::SyncState;
use ardia_state::sync_engine::scope::TransportError;

use crate::commits::Writer;
use crate::store::OpenError;
use crate::{AFTER_EDIT_MS, EngineStatus, Inner, SyncEngine};

const STOP_CRASHED: &str =
    "Sync couldn't be turned off because of an unexpected problem. Try again.";
const CYCLE_CRASHED: &str = "Sync ran into an unexpected problem. Ardia tries again by itself.";

pub(crate) struct Claimed<'a>(&'a AtomicBool);

impl<'a> Claimed<'a> {
    pub(crate) fn of(flag: &'a AtomicBool) -> Option<Self> {
        if flag.swap(true, Ordering::AcqRel) {
            return None;
        }
        Some(Claimed(flag))
    }
}

impl Drop for Claimed<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl SyncEngine {
    pub(crate) fn cycle(&self, retiring: bool, force_passwords: bool) {
        let ran = catch_unwind(AssertUnwindSafe(|| {
            self.cycle_once(retiring, force_passwords);
        }));
        if ran.is_ok() {
            return;
        }
        log::error!("[sync] a sync crashed; the next one goes on");
        let shown = catch_unwind(AssertUnwindSafe(|| {
            if self.enabled() && self.status().state != SyncState::Locked {
                self.publish_status(SyncState::Stalled, Some(CYCLE_CRASHED.to_owned()), None);
            }
        }));
        if shown.is_err() {
            log::error!("[sync] showing the crashed sync crashed too");
        }
    }

    pub(crate) fn undone_if_it_crashes<T>(
        inner: &mut Inner,
        work: impl FnOnce(&mut Inner) -> Result<T, TransportError>,
    ) -> Result<T, TransportError> {
        if let Some(problem) = inner.writer.problem() {
            return Err(TransportError::Failed(problem));
        }
        catch_unwind(AssertUnwindSafe(|| work(inner))).unwrap_or_else(|_| {
            log::error!("[sync] a sync crashed; it goes back to the last saved state");
            SyncEngine::go_back_after_a_crash(inner);
            let problem = inner.writer.problem();
            Err(TransportError::Failed(
                problem.unwrap_or_else(|| CYCLE_CRASHED.to_owned()),
            ))
        })
    }

    fn go_back_after_a_crash(inner: &mut Inner) {
        inner.writer.take_broken();
        let back = catch_unwind(AssertUnwindSafe(|| SyncEngine::go_back_to_head(inner)));
        if !back.unwrap_or(false) {
            log::error!("[sync] the last saved state couldn't be loaded after a crash");
            SyncEngine::save_nothing_more(inner);
        }
    }

    pub(crate) fn stop_or_go_back<'a>(
        &self,
        claimed: Claimed<'a>,
        stop: impl FnOnce(&mut Option<Claimed<'a>>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut claimed = Some(claimed);
        if let Ok(stopped) = catch_unwind(AssertUnwindSafe(|| stop(&mut claimed))) {
            return stopped;
        }
        log::error!("[sync] turning sync off crashed; it follows what was saved");
        if claimed.is_some() {
            self.follow_what_was_saved();
        }
        drop(claimed);
        if catch_unwind(AssertUnwindSafe(|| self.publish(None))).is_err() {
            log::error!("[sync] showing sync after a crash crashed too");
        }
        if self.enabled() {
            self.schedule(Duration::from_millis(AFTER_EDIT_MS));
            return Err(STOP_CRASHED.to_owned());
        }
        self.confirm_saved()
    }

    fn follow_what_was_saved(&self) {
        let mut inner = self.inner.lock();
        if !inner.writer.deferred() {
            SyncEngine::go_back_after_a_crash(&mut inner);
        }
        let (enabled, device, folder) = {
            let doc = inner.doc.lock();
            (doc.enabled, doc.device_id.clone(), doc.folder.clone())
        };
        if enabled {
            let outside = inner.writer.outside();
            outside.using(device.as_deref(), folder.as_deref());
            return;
        }
        inner.clock = None;
        inner.status = EngineStatus::default();
        drop(inner);
        self.memory.lock().clear();
        self.schedule.lock().forget_wakes();
    }

    pub(crate) fn save_nothing_more(inner: &mut Inner) {
        if inner.writer.deferred() {
            return;
        }
        let problem = OpenError::Io("it couldn't be loaded again after a crash".to_owned());
        let outside = Arc::clone(inner.writer.outside());
        inner.writer = Writer::new(Err(problem), outside, None);
    }
}
