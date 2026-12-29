use std::path::{Path, PathBuf};

use serde_json::Value;

#[cfg(unix)]
use super::os_fs::process_live_since;
use super::os_fs::{FileLock, TryLock};

pub const KNOWN_ROOTS: [&str; 2] = [
    "Library/Application Support/Ardia/CLI",
    ".local/share/ardia/cli",
];
pub const LOCK: &str = ".lock";
pub const CLI_HOME_KEY: &str = "cliHome";
const MAX_COMPONENT: usize = 64;
const SHARED_LOCK_GRACE: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacySpec {
    pub program: String,
    pub root: String,
    pub current: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyInstall {
    pub owner: String,
    pub program: String,
    pub base: PathBuf,
    pub relative: String,
    pub current: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Adoption {
    #[default]
    None,
    Adopted,
    Already,
    Failed,
    Busy,
}

pub fn is_component(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_COMPONENT
        && text != "."
        && text != ".."
        && !text.contains('/')
        && !text.contains('\\')
        && !text.contains('\0')
}

pub fn is_known_root(root: &str) -> bool {
    KNOWN_ROOTS.contains(&root) && root.split('/').all(is_component)
}

pub fn parse_spec(value: &Value, reserved: &[String]) -> Option<LegacySpec> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let spec = LegacySpec {
        program: text("program")?,
        root: text("root")?,
        current: text("current")?,
    };
    (reserved.contains(&spec.program) && is_known_root(&spec.root) && is_component(&spec.current))
        .then_some(spec)
}

pub fn is_legacy_version(name: &str) -> bool {
    if !is_component(name) {
        return false;
    }
    let name = name.strip_suffix(".partial").unwrap_or(name);
    let (core, pre) = match name.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (name, None),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let numbers: Vec<&str> = core.split('.').collect();
    let core_ok = numbers.len() == 3 && numbers.iter().all(|n| digits(n));
    let pre_ok = pre.is_none_or(|pre| {
        pre.split_once('.').is_some_and(|(word, n)| {
            !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase()) && digits(n)
        })
    });
    core_ok && pre_ok
}

impl LegacyInstall {
    pub fn folder(&self) -> PathBuf {
        if self.relative.is_empty() {
            self.base.clone()
        } else {
            self.base.join(&self.relative)
        }
    }

    pub fn launcher(&self) -> PathBuf {
        self.folder()
            .join(&self.current)
            .join("bin")
            .join(&self.program)
    }
}

pub fn resolve(
    owner: &str,
    spec: &LegacySpec,
    home: Option<&Path>,
    isolated: bool,
    cli_home: Option<&str>,
) -> Option<LegacyInstall> {
    let (base, relative) = if isolated {
        let base = PathBuf::from(cli_home?);
        (base.is_absolute().then_some(base)?, String::new())
    } else {
        let xdg_data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        legacy_root_for(std::env::consts::OS, home, xdg_data_home.as_deref())?
    };
    Some(LegacyInstall {
        owner: owner.to_owned(),
        program: spec.program.clone(),
        base,
        relative,
        current: spec.current.clone(),
    })
}

pub fn legacy_root_for(
    os: &str,
    home: Option<&Path>,
    xdg_data_home: Option<&Path>,
) -> Option<(PathBuf, String)> {
    match os {
        "macos" => Some((home?.to_path_buf(), KNOWN_ROOTS[0].to_owned())),
        "windows" => None,
        _ => match xdg_data_home.filter(|path| path.is_absolute()) {
            Some(data_home) => Some((data_home.to_path_buf(), "ardia/cli".to_owned())),
            None => Some((home?.to_path_buf(), KNOWN_ROOTS[1].to_owned())),
        },
    }
}

enum LockState {
    Acquired(FileLock),
    Busy,
    Failed,
}

pub struct Held {
    root: Option<os::Root>,
    lock: Option<FileLock>,
    pub outcome: Adoption,
}

impl Held {
    pub fn held(&self) -> bool {
        self.lock.is_some() && matches!(self.outcome, Adoption::Adopted | Adoption::Already)
    }
}

pub fn installed(entry: &LegacyInstall) -> bool {
    let Some(root) = os::open_root(entry) else {
        return false;
    };
    os::read_pointer(&root, &entry.current).is_some_and(|target| {
        is_legacy_version(&target) && os::has_owned_launcher(&root, &target, &entry.program)
    })
}

fn same_pointer(target: &str, managed: &Path) -> bool {
    Path::new(target) == managed
}

fn lock_exclusive(root: &os::Root) -> LockState {
    let Some(mut file) = os::open_lock(root) else {
        return LockState::Failed;
    };
    let waiting_until = std::time::Instant::now() + SHARED_LOCK_GRACE;
    loop {
        match FileLock::try_acquire(file) {
            TryLock::Held(lock) => return LockState::Acquired(lock),
            TryLock::Failed(_) => return LockState::Failed,
            TryLock::Busy(again) => {
                if std::time::Instant::now() >= waiting_until {
                    return LockState::Busy;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                file = again;
            }
        }
    }
}

pub fn lock(entry: &LegacyInstall, managed: &Path) -> Held {
    let Some(root) = os::open_root(entry) else {
        return Held {
            root: None,
            lock: None,
            outcome: Adoption::None,
        };
    };
    let lock = match lock_exclusive(&root) {
        LockState::Acquired(lock) => lock,
        LockState::Busy => {
            return Held {
                root: None,
                lock: None,
                outcome: Adoption::Busy,
            };
        }
        LockState::Failed => {
            return Held {
                root: None,
                lock: None,
                outcome: Adoption::Failed,
            };
        }
    };
    let outcome = match os::read_pointer(&root, &entry.current) {
        None => Adoption::None,
        Some(target) if same_pointer(&target, managed) => Adoption::Already,
        Some(target)
            if is_legacy_version(&target)
                && os::has_owned_launcher(&root, &target, &entry.program) =>
        {
            Adoption::Adopted
        }
        Some(_) => Adoption::None,
    };
    Held {
        root: Some(root),
        lock: Some(lock),
        outcome,
    }
}

pub fn adopt_locked(held: &Held, entry: &LegacyInstall, managed: &Path) -> Adoption {
    let Some(root) = held.root.as_ref().filter(|_| held.held()) else {
        return Adoption::Failed;
    };
    let Some(target) = os::read_pointer(root, &entry.current) else {
        return Adoption::Failed;
    };
    let mut outcome = Adoption::Already;
    if !same_pointer(&target, managed) {
        if !is_legacy_version(&target) || !os::has_owned_launcher(root, &target, &entry.program) {
            return Adoption::Failed;
        }
        if !os::swap_pointer(root, &entry.current, managed)
            || !os::read_pointer(root, &entry.current)
                .as_deref()
                .is_some_and(|after| same_pointer(after, managed))
        {
            return Adoption::Failed;
        }
        outcome = Adoption::Adopted;
    }
    for name in os::list_entries(root)
        .into_iter()
        .filter(|n| is_legacy_version(n))
    {
        if !os::has_owned_launcher(root, &name, &entry.program) || os::is_leased(root, &name) {
            continue;
        }
        os::trash_version(root, &name);
    }
    outcome
}

#[cfg(unix)]
#[path = "legacy_install/unix.rs"]
mod os;

#[cfg(not(unix))]
#[allow(dead_code)]
#[path = "legacy_install/windows.rs"]
mod os;

#[cfg(all(test, unix))]
pub(crate) mod tests;
