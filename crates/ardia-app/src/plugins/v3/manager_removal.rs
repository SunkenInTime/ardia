use std::sync::Arc;

use ardia_ui::plugins::model::{PluginRemoval, RemovalIdentity, SecretsLeft};
use futures::channel::oneshot;

use super::super::host::secrets::SecretStore;
use super::{Manager, WorkGuard};
use crate::plugins::secrets::may_be_left;

#[cfg(test)]
#[derive(Default)]
pub(super) struct Watched {
    silent: parking_lot::Mutex<Option<Arc<crate::plugins::secrets::silent::SilentStore>>>,
    queued: std::sync::atomic::AtomicUsize,
}

impl Manager {
    pub fn remove_in_background(
        self: &Arc<Self>,
        name: &str,
        confirmed: &RemovalIdentity,
    ) -> oneshot::Receiver<PluginRemoval> {
        let guard = WorkGuard::enter(self);
        let (tell, removal) = oneshot::channel();
        let (plugin, confirmed) = (name.to_owned(), confirmed.clone());
        let started = crate::counted::thread_under(
            "ardia-plugins-v3-remove",
            crate::counted::token(),
            move || {
                let guard = guard;
                let manager = &guard.0;
                let removal = if manager.owns_official(&plugin) {
                    manager.remove_confirmed_official(&plugin, &confirmed)
                } else {
                    manager.remove_confirmed_user(&plugin, &confirmed)
                };
                let _ = tell.send(removal);
            },
        );
        if let Err(problem) = started {
            log::warn!(target: "ardia_app::plugins::v3", "couldn't start removing {name}: {problem}");
        }
        removal
    }

    pub(super) fn turn_control_off_for(&self, name: &str) -> Result<(), String> {
        if name != crate::plugins::v3::CONTROL_PLUGIN {
            return Ok(());
        }
        self.env.turn_off_control().map_err(|problem| {
            log::warn!(target: "ardia_app::plugins::v3", "Command Line: couldn't turn off control: {problem}");
            crate::plugins::v3::NOT_REMOVED.to_owned()
        })
    }

    pub(super) fn removal_turn(&self) -> parking_lot::MutexGuard<'_, ()> {
        #[cfg(test)]
        if self.lifecycle.is_locked() {
            let queued = &self.removal_watch.queued;
            queued.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        self.lifecycle.lock()
    }

    #[cfg(all(test, unix))]
    pub(crate) fn queued_removals(&self) -> usize {
        let queued = &self.removal_watch.queued;
        queued.load(std::sync::atomic::Ordering::Acquire)
    }

    #[cfg(all(test, unix))]
    pub(crate) fn hold_lifecycle(&self) -> parking_lot::MutexGuard<'_, ()> {
        self.lifecycle.lock()
    }

    fn plugin_secrets(&self) -> Option<crate::plugins::secrets::PluginSecrets> {
        #[cfg(test)]
        {
            Some(if self.config.isolated {
                crate::plugins::secrets::PluginSecrets::isolated(self.config.data_dir.clone())
                    .answered_by(self.removal_watch.silent.lock().clone())
            } else {
                crate::plugins::secrets::PluginSecrets::keychain()
            })
        }
        #[cfg(not(test))]
        {
            (!self.config.isolated).then(crate::plugins::secrets::PluginSecrets::keychain)
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn answer_secrets_with(
        &self,
        store: Arc<crate::plugins::secrets::silent::SilentStore>,
    ) {
        *self.removal_watch.silent.lock() = Some(store);
    }

    pub(super) fn clear_secrets_later(&self, name: &str) -> Option<SecretsLeft> {
        let secrets = self.plugin_secrets()?;
        let clearing = self.clearing.begin(name);
        let (tell, left) = oneshot::channel();
        let plugin = name.to_owned();
        let kept = [SecretStore::namespace(name), plugin.clone()];
        let mut meanwhile = kept.each_ref().map(|kept| may_be_left(kept)).to_vec();
        meanwhile.dedup();
        let started = crate::counted::thread_under(
            "ardia-plugin-secrets",
            crate::counted::token(),
            move || {
                clearing.wait_for_earlier_calls();
                let problems: Vec<String> = kept
                    .iter()
                    .filter_map(|kept| secrets.clear(kept).err())
                    .collect();
                drop(clearing);
                let problem = (!problems.is_empty()).then(|| problems.join(" "));
                if let Some(problem) = &problem {
                    log::warn!(target: "ardia_app::plugins::v3", "{plugin}'s secrets weren't all cleared: {problem}");
                }
                let _ = tell.send(problem);
            },
        );
        if let Err(problem) = started {
            log::warn!(target: "ardia_app::plugins::v3", "{name}'s secrets couldn't be cleared: {problem}");
        }
        Some(SecretsLeft {
            meanwhile: meanwhile.join(" "),
            left,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::programs_tests::{bench, programs_manifest, tool, write_plugin};

    #[test]
    fn turning_on_a_plugin_that_is_removed_meanwhile_saves_no_access() {
        let bench = bench();
        let manager = &bench.manager;
        let folder = bench.data.join("Plugins").join("mine");
        let manifest = programs_manifest("mine", "1.0.0", &tool("mine"), "");
        write_plugin(&folder, &manifest, &["mine"]);
        manager.discover();
        assert!(manager.ids().iter().any(|id| id == "mine"));
        std::thread::scope(|scope| {
            let turning_on = manager.write_book(|book| {
                let turning_on = scope.spawn(|| manager.turn_on_with_access("mine", None));
                std::thread::sleep(std::time::Duration::from_millis(200));
                std::fs::remove_dir_all(&folder).unwrap();
                book.forget("mine").unwrap();
                turning_on
            });
            assert!(!turning_on.join().unwrap());
        });
        assert!(manager.book.lock().get("mine").is_none());
        manager.shutdown();
    }
}
