use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::{Condvar, Mutex};

use crate::platform::plugin_secrets as keychain;

pub const PLUGIN_KEYCHAIN_SERVICE: &str = "Ardia Connected Accounts";
pub const EARLIER_PLUGIN_KEYCHAIN_SERVICE: &str = "Ardia Plugins";

pub fn read_moving_earlier(
    current: impl FnOnce() -> Result<Option<String>, String>,
    earlier: impl FnOnce() -> Result<Option<String>, String>,
    keep: impl FnOnce(&str) -> Result<(), String>,
    forget_earlier: impl FnOnce() -> Result<(), String>,
) -> Result<Option<String>, String> {
    if let Some(value) = current()? {
        return Ok(Some(value));
    }
    let Some(value) = earlier()? else {
        return Ok(None);
    };
    if keep(&value).is_ok() {
        let _ = forget_earlier();
    }
    Ok(Some(value))
}
#[cfg(test)]
pub const ISOLATED_FILE: &str = "Plugin Secrets.json";
pub const MAX_KEYS: usize = 64;
pub const MAX_VALUE_BYTES: usize = 16 * 1024;
const MAX_ISOLATED_BYTES: u64 = 16 << 20;

pub fn is_secret_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn secret_account(plugin: &str, key: &str) -> String {
    format!("ardia.plugin.{plugin}.{key}")
}

pub fn may_be_left(plugin: &str) -> String {
    keychain::leftover(plugin, 0)
}

pub fn index_account(plugin: &str) -> String {
    format!("ardia.plugin-index.{plugin}")
}

#[derive(Clone, Default)]
struct ClearingNow {
    plugins: BTreeMap<String, usize>,
    calls: BTreeMap<String, usize>,
    waiting: usize,
    held: usize,
}

fn one_less(counts: &mut BTreeMap<String, usize>, plugin: &str) {
    if let Some(count) = counts.get_mut(plugin) {
        *count -= 1;
        if *count == 0 {
            counts.remove(plugin);
        }
    }
}

impl ClearingNow {
    fn begin(&mut self, plugin: &str) {
        *self.plugins.entry(plugin.to_owned()).or_default() += 1;
    }

    fn end(&mut self, plugin: &str) {
        one_less(&mut self.plugins, plugin);
    }

    fn enter(&mut self, plugin: &str) -> bool {
        let free = !self.plugins.contains_key(plugin);
        if free {
            *self.calls.entry(plugin.to_owned()).or_default() += 1;
        }
        free
    }

    fn leave(&mut self, plugin: &str) {
        one_less(&mut self.calls, plugin);
    }

    fn may_clear(&self, plugin: &str) -> bool {
        !self.calls.contains_key(plugin)
    }
}

#[derive(Default)]
pub struct Clearing {
    now: Mutex<ClearingNow>,
    ended: Condvar,
}

pub struct ClearingPlugin {
    clearing: Arc<Clearing>,
    plugin: String,
}

pub struct SecretCall {
    clearing: Arc<Clearing>,
    plugin: String,
}

impl Clearing {
    pub fn begin(self: &Arc<Self>, plugin: &str) -> ClearingPlugin {
        self.now.lock().begin(plugin);
        ClearingPlugin {
            clearing: Arc::clone(self),
            plugin: plugin.to_owned(),
        }
    }

    pub fn enter_once_cleared(self: &Arc<Self>, plugin: &str) -> SecretCall {
        let mut now = self.now.lock();
        now.waiting += 1;
        while !now.enter(plugin) {
            self.ended.wait(&mut now);
        }
        now.waiting -= 1;
        SecretCall {
            clearing: Arc::clone(self),
            plugin: plugin.to_owned(),
        }
    }

    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.now.lock().waiting
    }

    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.now.lock().held
    }
}

impl ClearingPlugin {
    pub fn wait_for_earlier_calls(&self) {
        let mut now = self.clearing.now.lock();
        now.held += 1;
        while !now.may_clear(&self.plugin) {
            self.clearing.ended.wait(&mut now);
        }
        now.held -= 1;
    }
}

impl Drop for ClearingPlugin {
    fn drop(&mut self) {
        self.clearing.now.lock().end(&self.plugin);
        self.clearing.ended.notify_all();
    }
}

impl Drop for SecretCall {
    fn drop(&mut self) {
        self.clearing.now.lock().leave(&self.plugin);
        self.clearing.ended.notify_all();
    }
}

pub struct PluginSecrets {
    isolated: Option<PathBuf>,
    lock: Mutex<()>,
    #[cfg(test)]
    silent: Option<Arc<silent::SilentStore>>,
}

impl PluginSecrets {
    pub fn keychain() -> Self {
        PluginSecrets {
            isolated: None,
            lock: Mutex::new(()),
            #[cfg(test)]
            silent: None,
        }
    }

    #[cfg(test)]
    pub fn isolated(dir: PathBuf) -> Self {
        PluginSecrets {
            isolated: Some(dir.join(ISOLATED_FILE)),
            lock: Mutex::new(()),
            silent: None,
        }
    }

    #[cfg(test)]
    pub fn answered_by(mut self, silent: Option<Arc<silent::SilentStore>>) -> Self {
        self.silent = silent;
        self
    }

    fn load(path: &Path) -> Option<BTreeMap<String, String>> {
        let recovered = crate::state_files::read_recovering(
            path,
            MAX_ISOLATED_BYTES,
            crate::state_files::string_map,
            crate::state_files::Restore::NowUnderCallersLock,
        )
        .ok()?;
        match recovered.bytes {
            Some(bytes) => serde_json::from_slice(&bytes).ok(),
            None if recovered.primary_broken => None,
            None => Some(BTreeMap::new()),
        }
    }

    fn read(&self, account: &str) -> Result<Option<String>, String> {
        #[cfg(test)]
        if let Some(silent) = &self.silent {
            silent.ask()?;
        }
        match &self.isolated {
            Some(path) => Ok(Self::load(path)
                .ok_or("The secrets file can't be read.")?
                .get(account)
                .cloned()),
            None => keychain::get(account),
        }
    }

    fn write(&self, account: &str, value: Option<&str>) -> Result<(), String> {
        match &self.isolated {
            Some(path) => {
                let mut all = Self::load(path).ok_or("The secrets file can't be read.")?;
                match value {
                    Some(value) => all.insert(account.to_owned(), value.to_owned()),
                    None => all.remove(account),
                };
                let json = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
                ardia_fs::durable::replace(
                    path,
                    &json,
                    ardia_fs::durable::Options::keeping_backup(crate::state_files::string_map)
                        .private(),
                )
                .map_err(|e| e.to_string())
            }
            None => match value {
                Some(value) => keychain::set(account, value),
                None => keychain::delete(account),
            },
        }
    }

    fn index(&self, plugin: &str) -> Result<Vec<String>, String> {
        match self.read(&index_account(plugin))? {
            None => Ok(Vec::new()),
            Some(text) => {
                serde_json::from_str(&text).map_err(|_| keychain::INDEX_UNREADABLE.to_owned())
            }
        }
    }

    pub fn keys(&self, plugin: &str) -> Result<Vec<String>, String> {
        let _guard = self.lock.lock();
        self.index(plugin)
    }

    pub fn get(&self, plugin: &str, key: &str) -> Result<Option<String>, String> {
        let _guard = self.lock.lock();
        self.read(&secret_account(plugin, key))
    }

    pub fn set(&self, plugin: &str, key: &str, value: &str) -> Result<(), String> {
        self.set_while(plugin, key, value, || true).map(|_| ())
    }

    pub fn set_while(
        &self,
        plugin: &str,
        key: &str,
        value: &str,
        still_running: impl FnOnce() -> bool,
    ) -> Result<bool, String> {
        let _guard = self.lock.lock();
        if !still_running() {
            return Ok(false);
        }
        let mut index = self.index(plugin)?;
        if !index.iter().any(|k| k == key) {
            if index.len() >= MAX_KEYS {
                return Err(format!("A plugin keeps at most {MAX_KEYS} secrets."));
            }
            index.push(key.to_owned());
            self.write(
                &index_account(plugin),
                Some(&serde_json::to_string(&index).unwrap_or_default()),
            )?;
        }
        self.write(&secret_account(plugin, key), Some(value))
            .map(|()| true)
    }

    pub fn delete(&self, plugin: &str, key: &str) -> Result<(), String> {
        let _guard = self.lock.lock();
        self.write(&secret_account(plugin, key), None)?;
        let mut index = self.index(plugin)?;
        index.retain(|k| k != key);
        self.write(
            &index_account(plugin),
            Some(&serde_json::to_string(&index).unwrap_or_default()),
        )
    }

    pub fn clear(&self, plugin: &str) -> Result<(), String> {
        let _guard = self.lock.lock();
        let Some(raw) = self
            .read(&index_account(plugin))
            .map_err(|problem| format!("{problem} {}", may_be_left(plugin)))?
        else {
            return Ok(());
        };
        let keys: Vec<String> =
            serde_json::from_str(&raw).map_err(|_| keychain::INDEX_UNREADABLE.to_owned())?;
        let remaining: Vec<String> = keys
            .into_iter()
            .filter(|key| self.write(&secret_account(plugin, key), None).is_err())
            .collect();
        let indexed = if remaining.is_empty() {
            self.write(&index_account(plugin), None)
        } else {
            self.write(
                &index_account(plugin),
                Some(&serde_json::to_string(&remaining).unwrap_or_default()),
            )
        };
        match (indexed, remaining.len()) {
            (Ok(()), 0) => Ok(()),
            (_, count) => Err(keychain::leftover(plugin, count)),
        }
    }
}

#[cfg(test)]
pub mod silent;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_for_a_plugin_waits_until_every_clearing_of_it_ends() {
        let clearing = Arc::new(Clearing::default());
        let first = clearing.begin("p");
        let second = clearing.begin("p");
        drop(clearing.enter_once_cleared("q"));
        let order = Arc::new(Mutex::new(Vec::new()));
        let caller = {
            let (clearing, order) = (Arc::clone(&clearing), Arc::clone(&order));
            std::thread::spawn(move || {
                let _call = clearing.enter_once_cleared("p");
                order.lock().push("called");
            })
        };
        while clearing.waiting() == 0 && order.lock().is_empty() {
            std::thread::yield_now();
        }
        drop(first);
        order.lock().push("cleared");
        drop(second);
        caller.join().unwrap();
        assert_eq!(*order.lock(), ["cleared", "called"]);
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Call {
        Asks,
        Entered,
        Stores,
        Leaves,
        Done,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Removal {
        Stops,
        Begins,
        Clears,
        Ends,
        Done,
    }

    #[derive(Clone)]
    struct Race {
        now: ClearingNow,
        calls: [Call; 3],
        removals: [Removal; 2],
        running: bool,
        kept: usize,
    }

    impl Race {
        fn call(&self, at: usize) -> Option<Race> {
            let mut next = self.clone();
            next.calls[at] = match self.calls[at] {
                Call::Asks => next.now.enter("p").then_some(Call::Entered)?,
                Call::Entered if self.running => Call::Stores,
                Call::Entered => Call::Leaves,
                Call::Stores => {
                    next.kept += 1;
                    Call::Leaves
                }
                Call::Leaves => {
                    next.now.leave("p");
                    Call::Done
                }
                Call::Done => return None,
            };
            Some(next)
        }

        fn removal(&self, at: usize) -> Option<Race> {
            let mut next = self.clone();
            next.removals[at] = match self.removals[at] {
                Removal::Stops => {
                    next.running = false;
                    Removal::Begins
                }
                Removal::Begins => {
                    next.now.begin("p");
                    Removal::Clears
                }
                Removal::Clears => {
                    self.now.may_clear("p").then_some(())?;
                    next.kept = 0;
                    Removal::Ends
                }
                Removal::Ends => {
                    next.now.end("p");
                    Removal::Done
                }
                Removal::Done => return None,
            };
            Some(next)
        }

        fn over(&self) -> bool {
            self.calls.iter().all(|call| *call == Call::Done)
                && self
                    .removals
                    .iter()
                    .all(|removal| *removal == Removal::Done)
        }
    }

    #[test]
    fn no_order_of_secret_calls_and_removals_leaves_a_secret_or_gets_stuck() {
        let first = Race {
            now: ClearingNow::default(),
            calls: [Call::Asks; 3],
            removals: [Removal::Stops; 2],
            running: true,
            kept: 0,
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut open = vec![(first, Vec::new())];
        while let Some((race, path)) = open.pop() {
            if !seen.insert((race.calls, race.removals, race.running, race.kept)) {
                continue;
            }
            let said_clean = race.removals.contains(&Removal::Done);
            assert!(!said_clean || race.kept == 0, "a secret stayed: {path:?}");
            let calls = (0..3).filter_map(|at| Some((format!("call {at}"), race.call(at)?)));
            let removals =
                (0..2).filter_map(|at| Some((format!("removal {at}"), race.removal(at)?)));
            let next: Vec<(String, Race)> = calls.chain(removals).collect();
            assert!(
                race.over() || !next.is_empty(),
                "nobody can go on: {path:?}"
            );
            for (step, race) in next {
                let mut path = path.clone();
                path.push(step);
                open.push((race, path));
            }
        }
        assert!(seen.len() > 500, "{} states", seen.len());
    }

    #[test]
    fn isolated_secrets_round_trip_with_an_index() {
        let dir = tempfile::tempdir().unwrap();
        let secrets = PluginSecrets::isolated(dir.path().to_path_buf());
        assert_eq!(secrets.get("p", "token").unwrap(), None);
        secrets.set("p", "token", "abc").unwrap();
        assert_eq!(secrets.get("p", "token").unwrap().as_deref(), Some("abc"));
        assert_eq!(secrets.index("p").unwrap(), vec!["token"]);
        secrets.delete("p", "token").unwrap();
        assert_eq!(secrets.get("p", "token").unwrap(), None);
        assert!(secrets.index("p").unwrap().is_empty());
        secrets.set("p", "a", "1").unwrap();
        secrets.set("p", "b", "2").unwrap();
        secrets.set("v3.p", "a", "9").unwrap();
        secrets.set("q", "a", "3").unwrap();
        secrets.clear("p").unwrap();
        assert_eq!(secrets.get("p", "a").unwrap(), None);
        assert_eq!(secrets.get("p", "b").unwrap(), None);
        assert!(secrets.keys("p").unwrap().is_empty());
        assert_eq!(secrets.get("v3.p", "a").unwrap().as_deref(), Some("9"));
        assert_eq!(secrets.get("q", "a").unwrap().as_deref(), Some("3"));
        secrets.clear("never-saved").unwrap();
        assert!(is_secret_key("api_key-2"));
        assert!(!is_secret_key("bad key"));
    }

    #[test]
    fn a_secret_under_the_earlier_service_moves_on_first_read() {
        let moved = std::cell::RefCell::new(Vec::<String>::new());
        let value = read_moving_earlier(
            || Ok(None),
            || Ok(Some("token".into())),
            |value| {
                moved.borrow_mut().push(format!("keep {value}"));
                Ok(())
            },
            || {
                moved.borrow_mut().push("forget".into());
                Ok(())
            },
        );
        assert_eq!(value, Ok(Some("token".into())));
        assert_eq!(*moved.borrow(), ["keep token", "forget"]);
    }

    #[test]
    fn the_earlier_copy_stays_when_it_couldnt_be_moved_and_a_current_one_wins() {
        let forgot = std::cell::Cell::new(false);
        let value = read_moving_earlier(
            || Ok(None),
            || Ok(Some("token".into())),
            |_| Err("refused".into()),
            || {
                forgot.set(true);
                Ok(())
            },
        );
        assert_eq!(value, Ok(Some("token".into())));
        assert!(!forgot.get());
        let current = read_moving_earlier(
            || Ok(Some("new".into())),
            || panic!("the earlier service isn't read when the current one has it"),
            |_| Ok(()),
            || Ok(()),
        );
        assert_eq!(current, Ok(Some("new".into())));
    }
}
