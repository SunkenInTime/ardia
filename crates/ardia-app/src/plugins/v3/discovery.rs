use std::path::{Path, PathBuf};

use super::manifest::{
    MANIFEST_FILE, MAX_MANIFEST_BYTES, ManifestV3, declares_v3, parse, valid_id,
};

pub const DATA_FOLDER: &str = "Plugins";
pub const CONFIG_FOLDER: &str = "plugins";
pub const MAX_V3_PLUGINS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Installed,
    Config,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub id: String,
    pub dir: PathBuf,
    pub source: Source,
    pub manifest: Result<ManifestV3, Vec<String>>,
}

pub fn roots(data_dir: &Path, config_dir: &Path) -> [(PathBuf, Source); 2] {
    [
        (data_dir.join(DATA_FOLDER), Source::Installed),
        (config_dir.join(CONFIG_FOLDER), Source::Config),
    ]
}

pub fn read_manifest_text(dir: &Path) -> Option<String> {
    crate::plugins::folders::read_regular_capped(&dir.join(MANIFEST_FILE), MAX_MANIFEST_BYTES).ok()
}

fn listed(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root)
        .map(|dir| {
            dir.filter_map(Result::ok)
                .filter(|entry| entry.path().is_dir())
                .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
                .filter(|name| valid_id(name))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

pub fn broken(dir: &Path) -> Option<Vec<String>> {
    if !dir.is_dir() {
        return None;
    }
    let Some(text) = read_manifest_text(dir) else {
        return Some(vec![format!("{MANIFEST_FILE} is missing or unreadable")]);
    };
    match serde_json::from_str::<serde_json::Value>(&text) {
        Err(error) => Some(vec![format!("{MANIFEST_FILE}: {error}")]),
        Ok(doc)
            if doc
                .get("manifest")
                .is_some_and(|version| version.as_i64() != Some(3)) =>
        {
            None
        }
        Ok(_) => Some(vec![format!(
            "{MANIFEST_FILE}: it needs \"manifest\": 3 and the fields a plugin declares"
        )]),
    }
}

pub fn keep_broken(found: &mut Vec<Found>, known: Vec<(String, PathBuf, Source)>) {
    for (id, dir, source) in known {
        if found.iter().any(|listed| listed.id == id) {
            continue;
        }
        if let Some(problems) = broken(&dir) {
            found.push(Found {
                id,
                dir,
                source,
                manifest: Err(problems),
            });
        }
    }
}

pub fn load(dir: &Path, name: &str) -> Option<Result<ManifestV3, Vec<String>>> {
    let text = read_manifest_text(dir)?;
    if !declares_v3(&text) {
        return None;
    }
    Some(parse(&text).and_then(|mut manifest| {
        if manifest.id == name {
            super::extension_access::load(dir, &mut manifest).map_err(|problem| vec![problem])?;
            Ok(manifest)
        } else {
            Err(vec![format!(
                "{MANIFEST_FILE}: id must be {name}, the folder's name"
            )])
        }
    }))
}

pub fn discover(roots: &[(PathBuf, Source)]) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    for (root, source) in roots {
        for name in listed(root) {
            if out.len() >= MAX_V3_PLUGINS {
                return out;
            }
            if out.iter().any(|found| found.id == name) {
                continue;
            }
            let dir = root.join(&name);
            let Some(manifest) = load(&dir, &name) else {
                continue;
            };
            out.push(Found {
                id: name,
                dir,
                source: *source,
                manifest,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, text: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(MANIFEST_FILE), text).unwrap();
    }

    #[test]
    fn discovery_finds_v3_folders_in_both_roots_and_skips_v2_ones() {
        let data = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let roots = roots(data.path(), config.path());
        write(
            &roots[0].0.join("chat"),
            r#"{"manifest":3,"id":"chat","name":"Chat","main":"main.ts"}"#,
        );
        write(
            &roots[1].0.join("chat"),
            r#"{"manifest":3,"id":"chat","name":"Shadowed","main":"main.ts"}"#,
        );
        write(
            &roots[1].0.join("notes"),
            r#"{"manifest":2,"name":"notes","title":"Notes","main":"index.js"}"#,
        );
        write(
            &roots[1].0.join("wrong"),
            r#"{"manifest":3,"id":"other","name":"Wrong","main":"main.ts"}"#,
        );
        let found = discover(&roots);
        let ids: Vec<&str> = found.iter().map(|found| found.id.as_str()).collect();
        assert_eq!(ids, vec!["chat", "wrong"]);
        assert_eq!(found[0].source, Source::Installed);
        assert_eq!(found[0].manifest.as_ref().unwrap().name, "Chat");
        assert!(found[1].manifest.as_ref().unwrap_err()[0].contains("folder's name"));
        assert!(load(&roots[1].0.join("notes"), "notes").is_none());
    }

    #[test]
    fn a_known_folder_stays_found_through_a_bad_save_but_not_once_deleted_or_moved_to_v2() {
        let data = tempfile::tempdir().unwrap();
        let dir = data.path().join("chat");
        let known = || vec![("chat".to_owned(), dir.clone(), Source::Installed)];
        for text in ["{}", "{ not json", r#"{"manifest":3}"#] {
            write(&dir, text);
            let mut found = Vec::new();
            keep_broken(&mut found, known());
            assert_eq!(found.len(), 1, "{text} keeps the plugin known");
            assert!(found[0].manifest.is_err());
        }
        std::fs::remove_file(dir.join(MANIFEST_FILE)).unwrap();
        let mut found = Vec::new();
        keep_broken(&mut found, known());
        assert_eq!(
            found.len(),
            1,
            "a briefly missing plugin.json keeps it known"
        );
        write(&dir, r#"{"manifest":2,"name":"chat"}"#);
        let mut found = Vec::new();
        keep_broken(&mut found, known());
        assert!(
            found.is_empty(),
            "a folder that became a v2 plugin is let go"
        );
        std::fs::remove_dir_all(&dir).unwrap();
        let mut found = Vec::new();
        keep_broken(&mut found, known());
        assert!(found.is_empty(), "a deleted folder is let go");
    }
}
