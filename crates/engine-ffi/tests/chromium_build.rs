use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn repo_path(relative: &str) -> String {
    match relative {
        "BUILD.gn" => "engine/gn/BUILD.gn".to_owned(),
        "include/ardia_core.h" => "crates/engine-ffi/include/ardia_core.h".to_owned(),
        "tests/chromium/ardia_core_rs_unittest.cc" => format!("crates/import-core/{relative}"),
        _ => relative.to_owned(),
    }
}

fn gn_local_paths() -> BTreeSet<String> {
    let text = fs::read_to_string(repo().join("engine/gn/BUILD.gn")).unwrap();
    text.split('"')
        .skip(1)
        .step_by(2)
        .filter(|value| {
            !value.starts_with("//")
                && !value.starts_with(':')
                && !value.contains('$')
                && value.contains('/')
                && value.contains('.')
        })
        .map(repo_path)
        .collect()
}

fn crate_sources() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for name in ["crypto", "sync-core", "engine-ffi"] {
        let krate = repo().join("crates").join(name);
        let src = krate.join("src");
        for file in fs::read_dir(&src).unwrap() {
            let file = file.unwrap().path();
            if file.extension().is_some_and(|extension| extension == "rs") {
                let relative = file
                    .strip_prefix(repo())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if relative != "crates/crypto/src/rustcrypto.rs" {
                    out.insert(relative);
                }
            }
        }
    }
    out
}

#[test]
fn the_gn_target_lists_every_crate_source() {
    let listed = gn_local_paths();
    for path in &listed {
        assert!(
            repo().join(path).is_file(),
            "BUILD.gn names {path}, which is not there"
        );
    }
    let rust: BTreeSet<String> = listed
        .iter()
        .filter(|path| path.ends_with(".rs") && path.contains("/src/"))
        .cloned()
        .collect();
    assert_eq!(
        rust,
        crate_sources(),
        "BUILD.gn and the crates' src folders disagree"
    );
}

#[test]
fn the_linux_engine_copies_exactly_what_the_gn_target_reads() {
    let copies = fs::read_to_string(repo().join("engine/linux/copies.tsv")).unwrap();
    let mut copied = BTreeSet::new();
    for line in copies.lines() {
        let Some((source, target)) = line.split_once('\t') else {
            continue;
        };
        let Some(relative) = target.strip_prefix("ardia/core_rs/") else {
            continue;
        };
        assert_eq!(source, repo_path(relative), "{line}");
        assert!(copied.insert(source.to_owned()), "copied twice: {source}");
    }
    let mut expected = gn_local_paths();
    expected.insert("engine/gn/BUILD.gn".to_owned());
    assert_eq!(
        copied, expected,
        "engine/linux/copies.tsv and BUILD.gn disagree"
    );
}
