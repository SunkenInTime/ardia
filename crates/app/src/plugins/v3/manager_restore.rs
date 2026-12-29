use std::sync::Arc;

use crate::plugins::v3::manager::{Manager, WorkGuard};
use crate::plugins::v3::manifest::ManifestV3;
use crate::plugins::v3::migrate::{self, LegacyApproval};
use crate::plugins::v3::{CONTROL_PLUGIN, official};

impl Manager {
    pub(super) fn approves_control(&self, manifest: &ManifestV3) -> bool {
        let approved = self.book.lock().get(&manifest.id).is_some_and(|grant| {
            grant.is_enabled()
                && !grant.is_pending_control()
                && grant.approved == manifest.capability_hash()
        });
        approved
            && matches!(
                migrate::legacy_approval(
                    &self.config.data_dir,
                    &self.official_catalog(),
                    &manifest.id,
                    manifest,
                ),
                LegacyApproval::ApprovedWithControl | LegacyApproval::NotApproved
            )
    }

    pub(super) fn remote_debugging_on(&self) -> bool {
        crate::program_control::remote_debugging_on(&self.config.data_dir)
    }

    pub fn finish_control_restore_in_background(self: &Arc<Self>) -> bool {
        let guard = WorkGuard::enter(self);
        crate::counted::thread_under("ardia-plugins-v3", crate::counted::token(), move || {
            let guard = guard;
            let _serial = guard.0.lifecycle.lock();
            let approved = guard.0.still_approves_control();
            guard.0.env.finish_control_restore(approved);
        })
        .is_ok()
    }

    fn still_approves_control(&self) -> bool {
        if self.closing() || self.refuses_in_safe_mode() || !self.is_running(CONTROL_PLUGIN) {
            return false;
        }
        let installed = official::verified_manifest(
            &self.official_catalog(),
            &official::read_receipts(&self.config.data_dir),
            CONTROL_PLUGIN,
            &self.official_root().join(CONTROL_PLUGIN),
        );
        installed.is_some_and(|manifest| self.approves_control(&manifest))
            && !self.remote_debugging_on()
    }
}
