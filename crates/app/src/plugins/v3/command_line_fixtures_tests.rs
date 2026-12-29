use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::programs_tests::Bench;
use crate::plugins::folders::PinEntry;
use crate::plugins::legacy_install::LegacySpec;
use crate::plugins::official::test_archives::sha;
use crate::plugins::official::{FetchCause, FetchCode, FetchFailure, Limits};
use crate::plugins::programs::tests::program_file;

pub fn cli_manifest(version: &str, extra_caps: &str) -> String {
    format!(
        r#"{{"manifest":3,"id":"cli","name":"Command Line","version":"{version}","official":true,"capabilities":{{"programs":true{extra_caps}}},"contributes":{{"programs":[{{"name":"ardia","path":"bin/{}","claim":true}}]}}}}"#,
        program_file("ardia")
    )
}

pub fn entry(bytes: &[u8], legacy: Option<LegacySpec>) -> PinEntry {
    PinEntry {
        name: "cli".into(),
        title: "Command Line".into(),
        icon: "terminal.fill".into(),
        version: "1.0.0".into(),
        sha256: sha(bytes),
        trusted: Vec::new(),
        preselected: true,
        blurb: "Drive Ardia from your terminal.".into(),
        file: Some("cli.tar.gz".into()),
        url: Some("https://example.invalid/cli.tar.gz".into()),
        reserved_programs: vec!["ardia".into()],
        example: None,
        legacy_install: legacy,
        v3: true,
    }
}

pub fn saved(bench: &Bench, bytes: &[u8]) -> PathBuf {
    let path = bench
        .scratch
        .root
        .join(format!("cli-{}.tar.gz", sha(bytes)));
    std::fs::write(&path, bytes).unwrap();
    path
}

pub(super) struct Shelf {
    archives: BTreeMap<String, Vec<u8>>,
    pub(super) asked: AtomicUsize,
}

impl Shelf {
    pub(super) fn holding(archives: &[(&str, &[u8])]) -> Arc<Shelf> {
        Arc::new(Shelf {
            archives: archives
                .iter()
                .map(|(url, bytes)| ((*url).to_owned(), bytes.to_vec()))
                .collect(),
            asked: AtomicUsize::new(0),
        })
    }
}

impl crate::plugins::official::Download for Shelf {
    fn download(
        &self,
        url: &str,
        to: &Path,
        _cancel: &Arc<AtomicBool>,
        _progress: &mut dyn FnMut(u64, u64),
        _limits: &Limits,
    ) -> Result<(), FetchFailure> {
        self.asked.fetch_add(1, Ordering::AcqRel);
        let Some(bytes) = self.archives.get(url) else {
            return Err(FetchFailure {
                code: FetchCode::Offline,
                cause: FetchCause::Network,
                detail: "you're offline".into(),
            });
        };
        std::fs::write(to, bytes).unwrap();
        Ok(())
    }
}

pub(super) const CLI_URL: &str = "https://example.invalid/cli.tar.gz";
pub(super) fn pinned(bytes: &[u8], version: &str) -> PinEntry {
    PinEntry {
        version: version.into(),
        ..entry(bytes, None)
    }
}
