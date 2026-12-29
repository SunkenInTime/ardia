use std::collections::BTreeSet;
use std::path::Path;

use parking_lot::Mutex;
use serde_json::{Value, json};

use super::crx;
use super::extensions::{
    ALREADY_HAD, ExtensionHost, INSTALL, INSTALL_CRX, Listed, NOT_INSTALLED, OTHER_ID, RELOAD,
    Synced, UNINSTALL, Wanted, listed, reload_args,
};
use super::staging::{Journal, Owned, Pending, valid_extension_id};

pub const MISMATCH: &str = "the engine installed a different extension than the package names";
pub const FORMAT_CHANGED: &str =
    "changing an installed extension between .crx and unpacked isn't supported; remove it first";

pub fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn trimmed(text: &str) -> String {
    text.strip_prefix("/private")
        .filter(|rest| rest.starts_with("/var/") || rest.starts_with("/tmp/"))
        .unwrap_or(text)
        .to_owned()
}

pub fn under(base: &Path, loaded: &str) -> bool {
    !loaded.is_empty() && Path::new(&trimmed(loaded)).starts_with(trimmed(&path_text(base)))
}

pub fn same_path(loaded: &str, staged: &Path) -> bool {
    let staged = trimmed(&path_text(staged));
    !loaded.is_empty() && trimmed(loaded).trim_end_matches('/') == staged.trim_end_matches('/')
}

pub fn in_crx_store(loaded: &str, id: &str) -> bool {
    let parts: Vec<_> = Path::new(loaded)
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts
        .windows(2)
        .any(|pair| pair[0] == "Extensions" && pair[1] == id)
}

pub(super) fn installed_id(reply: &Value) -> Result<String, String> {
    if reply.get("canceled").and_then(Value::as_bool) == Some(true) {
        return Err("the install was canceled".into());
    }
    reply
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| valid_extension_id(id))
        .map(str::to_owned)
        .ok_or_else(|| "the extension didn't load".into())
}

pub fn now_ms() -> i64 {
    state::store::now_ms()
}

pub struct Round<'a> {
    pub host: &'a dyn ExtensionHost,
    pub journal: &'a Mutex<Journal>,
    pub plugin: &'a str,
    pub owned_root: &'a Path,
    pub now_ms: i64,
    pub out: Synced,
}

impl<'a> Round<'a> {
    pub fn new(
        host: &'a dyn ExtensionHost,
        journal: &'a Mutex<Journal>,
        plugin: &'a str,
        owned_root: &'a Path,
    ) -> Round<'a> {
        Round {
            host,
            journal,
            plugin,
            owned_root,
            now_ms: now_ms(),
            out: Synced::default(),
        }
    }

    pub fn problem(&mut self, profile: &str, name: &str, problem: &str) {
        self.out
            .problems
            .push(format!("{name} in {profile}: {problem}"));
    }

    pub fn taken_over(&self, crx: bool, name: &str, item: &Listed) -> bool {
        if crx {
            let unpacked = item.location.eq_ignore_ascii_case("UNPACKED");
            let stray_path = !item.path.is_empty()
                && !in_crx_store(&item.path, &item.id)
                && !under(self.owned_root, &item.path);
            unpacked || stray_path
        } else {
            !same_path(&item.path, &self.owned_root.join(name))
        }
    }

    fn pending(&self, profile: &str, wanted: &Wanted, expected: Option<String>) -> Pending {
        Pending {
            plugin: self.plugin.to_owned(),
            name: wanted.name.clone(),
            profile: profile.to_owned(),
            expected_id: expected,
            path: path_text(&wanted.path),
            crx: wanted.crx,
            discard: false,
            landed: false,
            since_ms: self.now_ms,
        }
    }

    fn settle(&mut self, done: &Pending) {
        if let Err(problem) = self.journal.lock().settle(|known| !known.same_slot(done)) {
            self.out.problems.push(problem);
        }
    }

    fn record(&mut self, owned: Owned) -> bool {
        let recorded = self.journal.lock().record(owned);
        if let Err(problem) = &recorded {
            self.out.problems.push(problem.clone());
        }
        recorded.is_ok()
    }

    fn undo_install(&mut self, profile: &str, wanted: &Wanted, id: &str, reason: &str) {
        let slot = self.pending(profile, wanted, None);
        match self.host.call(profile, UNINSTALL, json!({ "id": id })) {
            Ok(_) => {
                self.settle(&slot);
                self.problem(
                    profile,
                    &wanted.name,
                    &format!("{reason}, so it was removed"),
                );
            }
            Err(error) => {
                let retry = Pending {
                    discard: true,
                    expected_id: Some(id.to_owned()),
                    ..slot.clone()
                };
                let kept = self.journal.lock().swap_pending(&slot, retry);
                let again = match kept {
                    Ok(()) => "Ardia will remove it on the next cleanup".to_owned(),
                    Err(problem) => format!("tracking it for cleanup failed too ({problem})"),
                };
                self.problem(
                    profile,
                    &wanted.name,
                    &format!("{reason}, and removing it failed ({error}); {again}"),
                );
            }
        }
    }

    fn expected(&self, wanted: &Wanted) -> Result<Option<String>, String> {
        if wanted.crx {
            crx::id_from_file(&wanted.path).map(Some)
        } else {
            crx::id_from_manifest_key(&wanted.path)
        }
    }

    fn launch(
        &mut self,
        profile: &str,
        wanted: &Wanted,
        expected: Option<String>,
        list: &[Listed],
    ) -> Result<(Pending, String), String> {
        let slot = self.pending(profile, wanted, expected);
        self.journal.lock().begin(slot.clone())?;
        let service = if wanted.crx { INSTALL_CRX } else { INSTALL };
        let args = json!({ "path": path_text(&wanted.path) });
        let preexisting: BTreeSet<String> = {
            let journal = self.journal.lock();
            list.iter()
                .filter(|item| {
                    !journal.owns(profile, &item.id)
                        && (wanted.crx || !under(self.owned_root, &item.path))
                })
                .map(|item| item.id.clone())
                .collect()
        };
        match self
            .host
            .call_pending(profile, service, args, &slot, &preexisting)
            .and_then(|reply| installed_id(&reply))
        {
            Ok(id) => Ok((slot, id)),
            Err(problem) => {
                if problem != super::lane::TIMED_OUT
                    && let Err(settle_problem) = self
                        .journal
                        .lock()
                        .settle(|known| !known.same_slot(&slot) || known.landed)
                {
                    self.out.problems.push(settle_problem);
                }
                Err(problem)
            }
        }
    }

    fn owned(&self, profile: &str, wanted: &Wanted, id: &str) -> Owned {
        Owned {
            plugin: self.plugin.to_owned(),
            name: wanted.name.clone(),
            profile: profile.to_owned(),
            id: id.to_owned(),
            digest: wanted.digest.clone(),
            crx: wanted.crx,
        }
    }

    pub fn install(&mut self, profile: &str, wanted: &Wanted, list: &[Listed]) {
        let expected = match self.expected(wanted) {
            Ok(expected) => expected,
            Err(problem) => return self.problem(profile, &wanted.name, &problem),
        };
        if let Some(expected) = &expected
            && let Some(item) = list.iter().find(|item| item.id == *expected)
            && (wanted.crx || !under(self.owned_root, &item.path))
        {
            return self.problem(profile, &wanted.name, ALREADY_HAD);
        }
        let (slot, id) = match self.launch(profile, wanted, expected.clone(), list) {
            Ok(launched) => launched,
            Err(problem) => return self.problem(profile, &wanted.name, &problem),
        };
        let preexisting = list.iter().find(|item| item.id == id);
        if wanted.crx && expected.as_deref() != Some(id.as_str()) {
            if preexisting.is_some() {
                self.settle(&slot);
                return self.problem(profile, &wanted.name, MISMATCH);
            }
            return self.undo_install(profile, wanted, &id, MISMATCH);
        }
        let ours = preexisting.is_none_or(|item| !wanted.crx && under(self.owned_root, &item.path));
        if !ours {
            self.settle(&slot);
            return self.problem(profile, &wanted.name, ALREADY_HAD);
        }
        let owned = self.owned(profile, wanted, &id);
        let recorded = self.journal.lock().record(owned.clone());
        if let Err(problem) = recorded {
            let _ = self.journal.lock().forget(|known| *known != owned);
            let reason = format!("Ardia couldn't record the install ({problem})");
            return self.undo_install(profile, wanted, &id, &reason);
        }
        self.settle(&slot);
        self.out.installed.push(owned);
    }

    fn refresh_crx(&mut self, profile: &str, wanted: &Wanted, owned: &Owned, list: &[Listed]) {
        match self.expected(wanted) {
            Err(problem) => return self.problem(profile, &wanted.name, &problem),
            Ok(Some(expected)) if expected == owned.id => {}
            Ok(_) => return self.problem(profile, &wanted.name, OTHER_ID),
        }
        let (slot, id) = match self.launch(profile, wanted, Some(owned.id.clone()), list) {
            Ok(launched) => launched,
            Err(problem) => return self.problem(profile, &wanted.name, &problem),
        };
        if id == owned.id {
            self.settle(&slot);
            return self.refreshed(profile, wanted, owned);
        }
        if list.iter().any(|item| item.id == id) {
            self.settle(&slot);
            self.problem(profile, &wanted.name, MISMATCH);
        } else {
            self.undo_install(profile, wanted, &id, MISMATCH);
        }
    }

    fn refresh_unpacked(&mut self, profile: &str, wanted: &Wanted, owned: &Owned) {
        let path = path_text(&wanted.path);
        let reloaded = match crx::id_from_manifest_key(&wanted.path) {
            Err(problem) => Err(problem),
            Ok(Some(expected)) if expected != owned.id => Err(OTHER_ID.to_owned()),
            Ok(_) => self
                .host
                .call(profile, RELOAD, reload_args(&owned.id, &path)),
        };
        match reloaded {
            Ok(_) => self.refreshed(profile, wanted, owned),
            Err(problem) => self.problem(profile, &wanted.name, &problem),
        }
    }

    fn refreshed(&mut self, profile: &str, wanted: &Wanted, owned: &Owned) {
        let next = self.owned(profile, wanted, &owned.id);
        if self.record(next.clone()) {
            self.out.reloaded.push(next);
        }
    }

    pub fn refresh(&mut self, profile: &str, wanted: &Wanted, owned: Owned, list: &[Listed]) {
        let current = list.iter().find(|item| item.id == owned.id);
        if current.is_some_and(|item| self.taken_over(owned.crx, &owned.name, item)) {
            let _ = self.journal.lock().forget(|known| *known != owned);
            return self.problem(profile, &wanted.name, ALREADY_HAD);
        }
        if owned.crx != wanted.crx {
            return self.problem(profile, &wanted.name, FORMAT_CHANGED);
        }
        if wanted.crx {
            self.refresh_crx(profile, wanted, &owned, list);
        } else {
            self.refresh_unpacked(profile, wanted, &owned);
        }
    }

    fn found<'l>(&self, entry: &Pending, list: &'l [Listed]) -> Option<&'l Listed> {
        list.iter().find(|item| match &entry.expected_id {
            Some(id) => item.id == *id,
            None => {
                !entry.crx && !entry.path.is_empty() && trimmed(&item.path) == trimmed(&entry.path)
            }
        })
    }

    fn proven(&self, entry: &Pending, item: &Listed) -> bool {
        !entry.crx
            || entry.discard
            || entry.landed
            || self.journal.lock().owns(&entry.profile, &item.id)
    }

    pub fn reconcile_pending(
        &mut self,
        profile: &str,
        wanted: &[Wanted],
        keep: &BTreeSet<String>,
        list: &[Listed],
    ) -> bool {
        let mut changed = false;
        let entries: Vec<Pending> = self
            .journal
            .lock()
            .pending_of(self.plugin)
            .into_iter()
            .filter(|entry| entry.profile == profile)
            .collect();
        for entry in entries {
            let found = self
                .found(&entry, list)
                .filter(|item| self.proven(&entry, item));
            let Some(item) = found else {
                if entry.stale(self.now_ms) {
                    self.settle(&entry);
                }
                continue;
            };
            let id = item.id.clone();
            let owns = self.journal.lock().owns(profile, &id);
            let foreign_path = if entry.discard && !entry.crx {
                !same_path(&item.path, Path::new(&entry.path))
            } else {
                self.taken_over(entry.crx, &entry.name, item)
            };
            if owns || foreign_path {
                self.settle(&entry);
                continue;
            }
            let declared =
                wanted.iter().any(|known| known.name == entry.name) || keep.contains(&entry.name);
            let wants = !entry.discard
                && declared
                && self
                    .journal
                    .lock()
                    .find(self.plugin, &entry.name, profile)
                    .is_none();
            changed = true;
            if wants {
                let owned = Owned {
                    plugin: self.plugin.to_owned(),
                    name: entry.name.clone(),
                    profile: profile.to_owned(),
                    id,
                    digest: String::new(),
                    crx: entry.crx,
                };
                if self.record(owned.clone()) {
                    self.out.installed.push(owned);
                    self.settle(&entry);
                }
                continue;
            }
            match self.host.call(profile, UNINSTALL, json!({ "id": id })) {
                Ok(_) => self.settle(&entry),
                Err(problem) if problem.contains(NOT_INSTALLED) => self.settle(&entry),
                Err(problem) => self.problem(profile, &entry.name, &problem),
            }
        }
        changed
    }

    pub fn profile(&mut self, profile: &str, wanted: &[Wanted], keep: &BTreeSet<String>) {
        let list = match listed(self.host, profile) {
            Ok(list) => list,
            Err(problem) => {
                self.out
                    .problems
                    .push(format!("couldn't list extensions in {profile}: {problem}"));
                return;
            }
        };
        let list = if self.reconcile_pending(profile, wanted, keep, &list) {
            listed(self.host, profile).unwrap_or(list)
        } else {
            list
        };
        for item in wanted {
            let owned = self
                .journal
                .lock()
                .find(self.plugin, &item.name, profile)
                .cloned();
            match owned {
                Some(owned) if list.iter().any(|listed| listed.id == owned.id) => {
                    if owned.crx != item.crx || owned.digest != item.digest {
                        self.refresh(profile, item, owned, &list);
                    }
                }
                Some(owned) => {
                    let _ = self.journal.lock().forget(|known| *known != owned);
                    self.install(profile, item, &list);
                }
                None => self.install(profile, item, &list),
            }
        }
        self.sweep_stale(profile, wanted, keep, &list);
    }

    pub fn remove(&mut self, owned: &Owned, list: &[Listed]) {
        let item = list.iter().find(|item| item.id == owned.id);
        if item.is_some_and(|item| self.taken_over(owned.crx, &owned.name, item)) {
            if let Err(problem) = self.journal.lock().forget(|known| known != owned) {
                self.out.problems.push(problem);
            }
            return;
        }
        if item.is_some()
            && let Err(problem) =
                self.host
                    .call(&owned.profile, UNINSTALL, json!({ "id": owned.id }))
            && !problem.contains(NOT_INSTALLED)
        {
            return self.problem(&owned.profile, &owned.name, &problem);
        }
        let gone = self.journal.lock().forget(|known| known != owned);
        match gone {
            Ok(_) => self.out.removed.push(owned.clone()),
            Err(problem) => self.out.problems.push(problem),
        }
    }

    fn sweep_stale(
        &mut self,
        profile: &str,
        wanted: &[Wanted],
        keep: &BTreeSet<String>,
        list: &[Listed],
    ) {
        let stale: Vec<Owned> = self
            .journal
            .lock()
            .of(self.plugin)
            .into_iter()
            .filter(|owned| owned.profile == profile)
            .filter(|owned| !keep.contains(&owned.name))
            .filter(|owned| wanted.iter().all(|item| item.name != owned.name))
            .collect();
        for owned in stale {
            self.remove(&owned, list);
        }
    }
}
