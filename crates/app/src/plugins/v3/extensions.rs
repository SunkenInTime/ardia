use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde_json::{Value, json};

use super::crx;
use super::extensions_round::{Round, under};
use super::staging::{self, Journal, Owned, Pending, valid_extension_id};

pub const LIST: &str = "ac_extensions_list";
pub const INSTALL: &str = "ac_extensions_install";
pub const INSTALL_CRX: &str = "ac_extensions_install_crx";
pub const RELOAD: &str = "ac_extensions_reload";
pub const UNINSTALL: &str = "ac_extensions_uninstall";
pub const NOT_INSTALLED: &str = "No such extension";
pub const MOVED_FOLDER: &str = "The extension no longer loads from the expected folder";

pub trait ExtensionHost: Send + Sync {
    fn profiles(&self) -> Vec<String>;

    fn call(&self, profile: &str, service: &str, args: Value) -> Result<Value, String>;

    fn call_pending(
        &self,
        profile: &str,
        service: &str,
        args: Value,
        slot: &Pending,
        preexisting: &BTreeSet<String>,
    ) -> Result<Value, String> {
        let _ = (slot, preexisting);
        self.call(profile, service, args)
    }
}

pub fn reload_args(id: &str, path: &str) -> Value {
    json!({ "id": id, "path": path })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub name: String,
    pub path: PathBuf,
    pub crx: bool,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: String,
    pub path: String,
    pub location: String,
    pub name: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub installed: Vec<Owned>,
    pub reloaded: Vec<Owned>,
    pub removed: Vec<Owned>,
    pub problems: Vec<String>,
}

pub fn listed(host: &dyn ExtensionHost, profile: &str) -> Result<Vec<Listed>, String> {
    let reply = host.call(profile, LIST, json!({}))?;
    Ok(reply
        .get("extensions")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let text = |key: &str| {
                        item.get(key)
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned()
                    };
                    let id = text("id");
                    valid_extension_id(&id).then(|| Listed {
                        id,
                        path: text("path"),
                        location: text("location"),
                        name: text("name"),
                        enabled: item.get("enabled").and_then(Value::as_bool) == Some(true),
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

pub const ALREADY_HAD: &str = "you already had this extension, so the plugin leaves it alone";
pub const OTHER_ID: &str = "the updated package has a different extension id";

pub fn sync(
    host: &dyn ExtensionHost,
    journal: &Mutex<Journal>,
    data_dir: &Path,
    plugin: &str,
    wanted: &[Wanted],
    keep: &BTreeSet<String>,
) -> Synced {
    let Some(owned_root) = staging::plugin_dir(data_dir, plugin) else {
        return Synced {
            problems: vec![format!("{plugin:?} isn't a plugin id")],
            ..Synced::default()
        };
    };
    let mut round = Round::new(host, journal, plugin, &owned_root);
    for profile in host.profiles() {
        round.profile(&profile, wanted, keep);
    }
    round.out
}

pub const PROFILE_NOT_LOADED: &str =
    "its profile isn't loaded, so the extension stays recorded until it is";
pub const UNLISTED: &str = "the engine couldn't list extensions, so the record stays until it can";

pub fn remove_all(
    host: &dyn ExtensionHost,
    journal: &Mutex<Journal>,
    data_dir: &Path,
    plugin: &str,
) -> Synced {
    let profiles = host.profiles();
    let waiting: BTreeSet<String> = journal
        .lock()
        .pending_of(plugin)
        .into_iter()
        .map(|pending| pending.profile)
        .collect();
    let owned_root = staging::plugin_dir(data_dir, plugin).unwrap_or_default();
    let mut round = Round::new(host, journal, plugin, &owned_root);
    let mut lists: BTreeMap<String, Result<Vec<Listed>, String>> = BTreeMap::new();
    let mut list_of = |profile: &str| {
        lists
            .entry(profile.to_owned())
            .or_insert_with(|| listed(host, profile))
            .clone()
    };
    for profile in waiting.iter().filter(|profile| profiles.contains(*profile)) {
        match list_of(profile) {
            Ok(list) => {
                round.reconcile_pending(profile, &[], &BTreeSet::new(), &list);
            }
            Err(problem) => round
                .out
                .problems
                .push(format!("{profile}: {UNLISTED} ({problem})")),
        }
    }
    let owned = journal.lock().of(plugin);
    for entry in owned {
        if profiles.contains(&entry.profile) {
            match list_of(&entry.profile) {
                Ok(list) => round.remove(&entry, &list),
                Err(problem) => round.out.problems.push(format!(
                    "{} in {}: {UNLISTED} ({problem})",
                    entry.name, entry.profile
                )),
            }
        } else {
            round.out.problems.push(format!(
                "{} in {}: {PROFILE_NOT_LOADED}",
                entry.name, entry.profile
            ));
        }
    }
    if !journal.lock().holds(plugin)
        && !owned_root.as_os_str().is_empty()
        && owned_root.exists()
        && let Err(error) = std::fs::remove_dir_all(&owned_root)
    {
        round
            .out
            .problems
            .push(format!("couldn't remove {}: {error}", owned_root.display()));
    }
    round.out
}

pub fn reconcile_orphans(
    host: &dyn ExtensionHost,
    journal: &Mutex<Journal>,
    data_dir: &Path,
    keep: &BTreeSet<String>,
) -> Synced {
    let mut out = Synced::default();
    if host.profiles().is_empty() {
        out.problems.push("no profile is loaded yet".into());
        return out;
    }
    let orphans: BTreeSet<String> = journal
        .lock()
        .plugins()
        .into_iter()
        .filter(|plugin| !keep.contains(plugin))
        .collect();
    for plugin in orphans {
        let done = remove_all(host, journal, data_dir, &plugin);
        out.removed.extend(done.removed);
        out.problems.extend(done.problems);
    }
    if let Ok(entries) = std::fs::read_dir(staging::root(data_dir)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if folder
                && super::manifest::valid_id(&name)
                && !keep.contains(&name)
                && !journal.lock().holds(&name)
            {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    out
}

pub type Foreign = BTreeMap<String, BTreeSet<String>>;

pub fn foreign_ids(
    host: &dyn ExtensionHost,
    journal: &Mutex<Journal>,
    owned_root: &Path,
) -> Foreign {
    let mut out = Foreign::new();
    for profile in host.profiles() {
        let mine = out.entry(profile.clone()).or_default();
        let Ok(list) = listed(host, &profile) else {
            continue;
        };
        let journal = journal.lock();
        let ours = |id: &str| {
            journal.owns(&profile, id)
                || journal.pending().iter().any(|entry| {
                    entry.profile == profile && entry.expected_id.as_deref() == Some(id)
                })
        };
        mine.extend(
            list.into_iter()
                .filter(|item| !ours(&item.id) && !under(owned_root, &item.path))
                .map(|item| item.id),
        );
    }
    out
}

pub fn vet(
    candidate: &Path,
    installed_at: &Path,
    crx: bool,
    journaled: &BTreeSet<String>,
    foreign: &Foreign,
) -> Result<(), String> {
    let id = if crx {
        crx::id_from_file(candidate)?
    } else {
        crx::unpacked_id(candidate, installed_at)?
    };
    if journaled.iter().any(|known| *known != id) {
        return Err(OTHER_ID.into());
    }
    let everywhere = !foreign.is_empty() && foreign.values().all(|ids| ids.contains(&id));
    if journaled.is_empty() && everywhere {
        return Err(ALREADY_HAD.into());
    }
    Ok(())
}
