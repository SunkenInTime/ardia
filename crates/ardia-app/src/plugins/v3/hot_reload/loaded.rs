use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use ardia_fs::settled_times::AskedAt;
use ardia_shell::{DirectorySource, ModuleSource};
use parking_lot::Mutex;

use super::super::discovery;
use super::super::manifest::{MANIFEST_FILE, ManifestV3};
use super::super::scripts::read_source;
use super::fingerprint::{MAX_ENTRIES, fnv};
use crate::plugins::official::Pinned;

const MAX_NOTED: usize = MAX_ENTRIES * 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Module,
    PageAsset,
}

struct Noted {
    began: AskedAt,
    manifest: Option<ManifestV3>,
    checked: OnceLock<Arc<Pinned>>,
    files: Mutex<BTreeMap<(Kind, String), Option<u64>>>,
}

#[derive(Clone)]
pub struct Loaded(Arc<Noted>);

struct NotedSource {
    source: DirectorySource,
    loaded: Loaded,
}

fn digest(text: Option<&str>) -> Option<u64> {
    text.map(|text| fnv(text.as_bytes()))
}

impl Default for Loaded {
    fn default() -> Self {
        Loaded::starting(None)
    }
}

impl Loaded {
    pub fn starting(manifest: Option<ManifestV3>) -> Loaded {
        Loaded(Arc::new(Noted {
            began: AskedAt::now(),
            manifest,
            checked: OnceLock::new(),
            files: Mutex::default(),
        }))
    }

    fn note<T>(
        &self,
        kind: Kind,
        path: &str,
        read: impl FnOnce() -> T,
        text: impl FnOnce(&T) -> Option<&str>,
    ) -> T {
        let mut files = self.0.files.lock();
        let held = read();
        if files.len() < MAX_NOTED {
            files
                .entry((kind, path.to_owned()))
                .or_insert_with(|| digest(text(&held)));
        }
        held
    }

    pub fn source(&self, dir: &Path) -> Arc<dyn ModuleSource> {
        Arc::new(NotedSource {
            source: DirectorySource::new(dir),
            loaded: self.clone(),
        })
    }

    pub fn page_asset(&self, dir: &Path, relative: &str) -> Result<String, String> {
        let read = || read_source(dir, relative);
        self.note(Kind::PageAsset, relative, read, |text| text.as_deref().ok())
    }

    pub fn changed_since(&self, id: &str, dir: &Path, found: Option<&ManifestV3>) -> Vec<String> {
        let source = DirectorySource::new(dir);
        let now = |kind: Kind, path: &str| match kind {
            Kind::Module => digest(source.read(path).as_deref()),
            Kind::PageAsset => digest(read_source(dir, path).ok().as_deref()),
        };
        let files = self.0.files.lock().clone();
        let mut changed: Vec<String> = files
            .into_iter()
            .filter(|((kind, path), then)| now(*kind, path) != *then)
            .map(|((_, path), _)| path)
            .collect();
        let manifest = discovery::load(dir, id).and_then(Result::ok);
        if manifest.as_ref() != self.0.manifest.as_ref().or(found) {
            changed.push(MANIFEST_FILE.to_owned());
        }
        changed
    }

    pub fn passed_its_check(&self, pinned: &Arc<Pinned>) {
        self.0.checked.get_or_init(|| Arc::clone(pinned));
    }

    pub fn checked(&self) -> Option<Arc<Pinned>> {
        self.0.checked.get().cloned()
    }

    pub fn changed_since_its_check(&self, dir: &Path) -> Vec<String> {
        let mut left = MAX_ENTRIES;
        match self.0.checked.get() {
            Some(checked) if !settled(dir, self.0.began, &mut left) => checked
                .changed_in("", dir)
                .unwrap_or_else(|| vec![MANIFEST_FILE.to_owned()]),
            _ => Vec::new(),
        }
    }

    pub fn is_the_same_start(&self, other: &Loaded) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn is_module(&self, path: &str) -> bool {
        let files = self.0.files.lock();
        files.contains_key(&(Kind::Module, path.to_owned()))
    }

    pub fn may_have_missed(&self, dir: &Path, manifest: &ManifestV3) -> bool {
        let mut left = MAX_ENTRIES;
        let declared = &manifest.contributions.extensions;
        declared
            .iter()
            .any(|decl| !settled(&dir.join(&decl.path), self.0.began, &mut left))
    }
}

impl ModuleSource for NotedSource {
    fn read(&self, path: &str) -> Option<String> {
        let read = || self.source.read(path);
        self.loaded
            .note(Kind::Module, path, read, |text| text.as_deref())
    }

    fn exists(&self, path: &str) -> bool {
        self.source.exists(path) || self.read(path).is_some()
    }
}

fn settled(path: &Path, began: AskedAt, left: &mut usize) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if *left == 0 || !began.sees_every_later_change_to(&meta) {
        return false;
    }
    *left -= 1;
    !meta.is_dir()
        || std::fs::read_dir(path).is_ok_and(|mut entries| {
            entries.all(|entry| entry.is_ok_and(|entry| settled(&entry.path(), began, left)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_being_loaded_is_noted_before_anything_is_compared() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.ts");
        std::fs::write(&file, "first").unwrap();
        let loaded = Loaded::default();
        let source = DirectorySource::new(dir.path());
        let read = || {
            let text = source.read("main.ts");
            std::fs::write(&file, "second").unwrap();
            assert!(loaded.0.files.is_locked(), "a comparison can run now");
            text
        };
        let text = loaded.note(Kind::Module, "main.ts", read, |text| text.as_deref());
        assert_eq!(text.as_deref(), Some("first"));
        assert_eq!(
            loaded.changed_since("plugin", dir.path(), None),
            vec!["main.ts"]
        );
    }

    #[test]
    fn a_file_changed_between_the_check_and_its_first_read_counts_as_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.ts");
        std::fs::write(&file, "checked").unwrap();
        let loaded = Loaded::default();
        assert!(loaded.changed_since_its_check(dir.path()).is_empty());
        let pinned = crate::plugins::official::tree_pinned(dir.path()).unwrap();
        loaded.passed_its_check(&Arc::new(pinned));
        assert!(loaded.changed_since_its_check(dir.path()).is_empty());
        std::fs::write(&file, "swapped").unwrap();
        let read = loaded.source(dir.path()).read("main.ts");
        assert_eq!(read.as_deref(), Some("swapped"));
        assert!(loaded.changed_since("plugin", dir.path(), None).is_empty());
        assert_eq!(loaded.changed_since_its_check(dir.path()), vec!["main.ts"]);
    }

    #[test]
    fn a_missing_module_that_appears_counts_as_a_change() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = Loaded::default();
        let source = loaded.source(dir.path());
        assert!(!source.exists("late.ts"));
        assert!(source.read("gone.ts").is_none());
        let changed = || loaded.changed_since("plugin", dir.path(), None);
        assert!(changed().is_empty());
        std::fs::write(dir.path().join("late.ts"), "").unwrap();
        assert_eq!(changed(), vec!["late.ts"]);
        assert!(source.exists("late.ts"));
        assert_eq!(changed(), vec!["late.ts"], "the first answer counts");
    }

    #[test]
    fn a_folder_counts_as_settled_only_two_seconds_after_its_last_change() {
        use ardia_fs::settled_times::{FILE_TIME_STEP, clock::after_the_last_change};
        let dir = tempfile::tempdir().unwrap();
        let inside = dir.path().join("inside");
        std::fs::create_dir(&inside).unwrap();
        let file = inside.join("bg.js");
        std::fs::write(&file, "1").unwrap();
        let settles = |after, mut left: usize| {
            let began = after_the_last_change(&file, after, AskedAt::now);
            settled(dir.path(), began, &mut left)
        };
        assert!(settles(FILE_TIME_STEP * 2, MAX_ENTRIES));
        assert!(!settles(std::time::Duration::ZERO, MAX_ENTRIES));
        assert!(!settles(FILE_TIME_STEP * 2, 2), "too many files to be sure");
        let gone = dir.path().join("gone");
        assert!(!settled(&gone, AskedAt::now(), &mut 9));
    }
}
