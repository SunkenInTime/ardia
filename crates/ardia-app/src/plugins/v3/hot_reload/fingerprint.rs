use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use ardia_fs::file_id::{self, FileId};

pub const MAX_ENTRIES: usize = 4096;
pub const MAX_DEPTH: usize = 16;
pub const HASHED_BYTES: u64 = 256 * 1024;
pub const SKIPPED: &[&str] = &[".git", "node_modules", ".DS_Store", "target"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub len: u64,
    pub modified_ns: u128,
    pub digest: u64,
    pub undigested: Option<FileId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fingerprint {
    files: BTreeMap<String, Stamp>,
    seen: usize,
    capped: bool,
}

pub(super) fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn digest(path: &Path) -> u64 {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(HASHED_BYTES).read_to_end(&mut bytes))
        .map_or(0, |_| fnv(&bytes))
}

fn stamp(path: &Path, meta: &std::fs::Metadata) -> Stamp {
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    let (digest, undigested) = if meta.len() <= HASHED_BYTES {
        (digest(path), None)
    } else {
        (0, file_id::entry(path).ok().and_then(|(_, id)| id))
    };
    Stamp {
        len: meta.len(),
        modified_ns,
        digest,
        undigested,
    }
}

fn budgeted(dir: &Path, out: &mut Fingerprint) -> Vec<std::fs::DirEntry> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut kept = Vec::new();
    for entry in entries {
        if out.seen >= MAX_ENTRIES {
            out.capped = true;
            break;
        }
        out.seen += 1;
        if let Ok(entry) = entry {
            kept.push(entry);
        }
    }
    kept.sort_by_key(|entry| entry.file_name());
    kept
}

fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Fingerprint) {
    if depth > MAX_DEPTH || out.capped {
        return;
    }
    for entry in budgeted(dir, out) {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if SKIPPED.contains(&name) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let relative = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        if meta.is_dir() {
            walk(&path, &relative, depth + 1, out);
        } else if meta.is_file() {
            out.files.insert(relative, stamp(&path, &meta));
        }
    }
}

impl Fingerprint {
    pub fn scan(dir: &Path) -> Fingerprint {
        let mut out = Fingerprint::default();
        walk(dir, "", 0, &mut out);
        out
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn capped(&self) -> bool {
        self.capped
    }

    pub fn changed_since(&self, older: &Fingerprint) -> Vec<String> {
        let mut changed: Vec<String> = self
            .files
            .iter()
            .filter(|(path, stamp)| older.files.get(*path).is_none_or(|then| then != *stamp))
            .map(|(path, _)| path.clone())
            .collect();
        changed.extend(
            older
                .files
                .keys()
                .filter(|path| !self.files.contains_key(*path))
                .cloned(),
        );
        changed.sort();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn edits_additions_and_removals_show_up_by_relative_path() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "plugin.json", "{}");
        write(dir.path(), "src/panel.tsx", "a");
        write(dir.path(), "styles/page.css", "b{}");
        let before = Fingerprint::scan(dir.path());
        assert_eq!(before.len(), 3);
        assert!(
            Fingerprint::scan(dir.path())
                .changed_since(&before)
                .is_empty()
        );
        write(dir.path(), "src/panel.tsx", "b");
        write(dir.path(), "src/new.ts", "1");
        std::fs::remove_file(dir.path().join("styles/page.css")).unwrap();
        let after = Fingerprint::scan(dir.path());
        assert_eq!(
            after.changed_since(&before),
            vec!["src/new.ts", "src/panel.tsx", "styles/page.css"]
        );
    }

    #[test]
    fn same_length_same_instant_edits_are_still_seen_through_the_digest() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "main.ts", "aaaa");
        let before = Fingerprint::scan(dir.path());
        let file = dir.path().join("main.ts");
        let modified = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::fs::write(&file, "bbbb").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(
            Fingerprint::scan(dir.path()).changed_since(&before),
            vec!["main.ts"]
        );
    }

    #[test]
    fn a_replaced_file_too_big_to_digest_is_seen_at_the_same_length_and_times() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir_in(dir.path().parent().unwrap()).unwrap();
        let [file, other] = [&dir, &outside].map(|at| at.path().join("bundle.js"));
        let length = usize::try_from(HASHED_BYTES).unwrap() + 1;
        std::fs::write(&file, "a".repeat(length)).unwrap();
        std::fs::write(&other, "b".repeat(length)).unwrap();
        file_id::give_the_same_times([&file, &other]);
        let before = Fingerprint::scan(dir.path());
        assert!(
            Fingerprint::scan(dir.path())
                .changed_since(&before)
                .is_empty()
        );
        std::fs::rename(&other, &file).unwrap();
        assert_eq!(
            Fingerprint::scan(dir.path()).changed_since(&before),
            vec!["bundle.js"]
        );
    }

    #[test]
    fn dependency_and_vcs_folders_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "node_modules/x/index.js", "1");
        write(dir.path(), ".git/HEAD", "ref");
        write(dir.path(), "src/main.ts", "1");
        let prints = Fingerprint::scan(dir.path());
        assert_eq!(prints.len(), 1);
        assert!(!prints.capped());
    }

    #[test]
    fn folders_and_files_share_one_entry_budget_and_the_scan_stops_at_it() {
        let dir = tempfile::tempdir().unwrap();
        for at in 0..(MAX_ENTRIES + 40) {
            std::fs::create_dir(dir.path().join(format!("d{at:05}"))).unwrap();
        }
        write(dir.path(), "d00000/inside.ts", "1");
        let prints = Fingerprint::scan(dir.path());
        assert!(prints.capped());
        assert!(prints.seen <= MAX_ENTRIES, "{}", prints.seen);
        assert!(prints.len() <= 1);
    }

    #[test]
    fn a_missing_folder_scans_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Fingerprint::scan(&dir.path().join("gone")).is_empty());
    }
}
