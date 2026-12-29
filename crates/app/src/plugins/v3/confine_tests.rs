use std::path::{Path, PathBuf};

use serde_json::json;

use super::bridge_shim::{self, BridgeConfig, WORKER_BESIDE};

fn config() -> BridgeConfig {
    BridgeConfig {
        port: 4100,
        token: "secret".into(),
        plugin_id: "p".into(),
    }
}

fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = vec![root.to_path_buf()];
    while let Some(dir) = waiting.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                waiting.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

fn extension(root: &Path, worker: &str) -> (PathBuf, String) {
    let dir = root.join("one/two/three/ext");
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = json!({
        "manifest_version": 3,
        "name": "E",
        "version": "1",
        "background": { "service_worker": worker },
    })
    .to_string();
    std::fs::write(dir.join("manifest.json"), &manifest).unwrap();
    (dir, manifest)
}

#[test]
fn a_service_worker_outside_the_extension_is_refused_before_anything_is_written() {
    for worker in [
        "a/../../../../tmp/pwned/sw.js",
        "../sw.js",
        "a\\..\\..\\..\\..\\tmp\\pwned\\sw.js",
        "C:\\pwned\\sw.js",
        "C:/pwned/sw.js",
        "\\\\server\\share\\sw.js",
        "//evil/sw.js",
        "a//sw.js",
        "a/./sw.js",
        "sw\u{0}.js",
        "~/sw.js",
        "",
    ] {
        let root = tempfile::tempdir().unwrap();
        let (dir, manifest) = extension(root.path(), worker);
        let refused = bridge_shim::inject(&dir, &config(), "ext").unwrap_err();
        assert!(refused.contains("service_worker"), "{worker:?}: {refused}");
        assert_eq!(
            files_under(root.path()),
            vec![dir.join("manifest.json")],
            "{worker:?} wrote nothing anywhere"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("manifest.json")).unwrap(),
            manifest
        );
    }
    for (worker, wrapper) in [
        ("./sw.js", WORKER_BESIDE.to_owned()),
        ("/sw.js", WORKER_BESIDE.to_owned()),
        ("js/sw.js", format!("js/{WORKER_BESIDE}")),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (dir, _) = extension(root.path(), worker);
        bridge_shim::inject(&dir, &config(), "ext").unwrap();
        assert!(dir.join(&wrapper).is_file(), "{worker}");
        assert!(
            files_under(root.path())
                .iter()
                .all(|file| file.starts_with(&dir)),
            "{worker}"
        );
    }
}

#[test]
fn an_extension_that_ships_the_wrapper_name_fails_without_losing_its_file() {
    for (worker, shipped) in [
        ("sw.js", WORKER_BESIDE.to_owned()),
        ("sw.js", format!("{}/helper.js", bridge_shim::SHIM_DIR)),
        ("js/sw.js", format!("js/{WORKER_BESIDE}")),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (dir, manifest) = extension(root.path(), worker);
        let own = dir.join(&shipped);
        std::fs::create_dir_all(own.parent().unwrap()).unwrap();
        std::fs::write(&own, "the extension's own file").unwrap();
        let refused = bridge_shim::inject(&dir, &config(), "ext").unwrap_err();
        assert!(refused.contains("already has its own"), "{refused}");
        assert_eq!(
            std::fs::read_to_string(&own).unwrap(),
            "the extension's own file"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("manifest.json")).unwrap(),
            manifest
        );
    }
}

#[test]
fn the_wrapper_never_replaces_an_existing_file() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("kept.js");
    std::fs::write(&file, "kept").unwrap();
    let error = bridge_shim::write_new(&file, b"replaced").unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
}
