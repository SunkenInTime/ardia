use std::path::{Path, PathBuf};
use std::time::Duration;

use ardia_shell_migration::names::{CHROMIUM_FOLDER, Direction, LOCAL_STATE};
use ardia_shell_migration::{ChromiumReport, ChromiumStage, Faults, Layout, Outcome, Sealer};

const APP_FOLDER: &str = "Ardia";
const WEBUI_FOLDER: &str = "Ardia WebUI";
const TRIES: u64 = 5;
const WAIT_FOR_ANOTHER_COPY: Duration = Duration::from_secs(600);
const WAIT_FOR_A_CLOSING_APP: Duration = Duration::from_secs(30);
const LOOK_AGAIN: Duration = Duration::from_millis(500);

fn saved(data_dir: &Path, name: &str) -> serde_json::Value {
    crate::adopt::read_regular(data_dir, name)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn moved_aside(data_dir: &Path, progress: &serde_json::Value) -> bool {
    let kept = match std::fs::read_dir(data_dir.join(Direction::BackToApp.kept_folder())) {
        Ok(kept) => kept,
        Err(problem) => return problem.kind() != std::io::ErrorKind::NotFound,
    };
    let planned: Vec<&str> = progress["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pair| pair[1].as_str())
        .collect();
    kept.into_iter().any(|run| {
        run.map_or(true, |run| {
            let there = |name: &&str| std::fs::symlink_metadata(run.path().join(name)).is_ok();
            planned.iter().any(there)
        })
    })
}

fn half_swapped(data_dir: &Path) -> bool {
    let progress = saved(data_dir, Direction::BackToApp.progress());
    if progress.is_null() {
        return false;
    }
    let installed = progress["installed"].as_array();
    installed.is_some_and(|names| !names.is_empty())
        || (progress["mode"] == "replace" && progress["local_state"] == true)
        || moved_aside(data_dir, &progress)
}

fn finished(data_dir: &Path) -> bool {
    let marker = saved(data_dir, Direction::BackToApp.marker());
    ardia_shell_migration::chromium::valid_chromium_marker(&marker)
}

pub fn due(local: &Path) -> bool {
    let (data_dir, earlier) = (local.join(APP_FOLDER), local.join(WEBUI_FOLDER));
    let file = |path: PathBuf| crate::adopt::regular_file(&path).unwrap_or(false);
    let there = |name: &str| std::fs::symlink_metadata(data_dir.join(name)).is_ok();
    if !file(earlier.join(CHROMIUM_FOLDER).join(LOCAL_STATE))
        || !file(earlier.join(crate::webui_import::SESSION))
        || finished(&data_dir)
    {
        return false;
    }
    let way = Direction::BackToApp;
    let tried = saved(&data_dir, way.attempt())["attempt"]
        .as_u64()
        .unwrap_or_default();
    let used = there(crate::instance::LOCK_FILE);
    let begun = there(way.progress()) || there(way.attempt());
    !used || (begun && tried < TRIES) || half_swapped(&data_dir)
}

pub fn bring_back(
    local: &Path,
    sealer: &dyn Sealer,
    mut sleep: impl FnMut(Duration),
) -> Option<ChromiumReport> {
    if !due(local) {
        return None;
    }
    let layout = Layout::back_to_app(local, false);
    let mut waited = Duration::ZERO;
    let mut look = ardia_shell_migration::return_chromium
        as fn(&Layout, &dyn Sealer, &Faults) -> ChromiumReport;
    loop {
        let report = look(&layout, sealer, &Faults::default());
        if report.failed_stage == Some(ChromiumStage::InUse) {
            look = ardia_shell_migration::return_chromium_again;
        }
        let limit = match report.failed_stage {
            Some(ChromiumStage::Lock) => WAIT_FOR_ANOTHER_COPY,
            _ => WAIT_FOR_A_CLOSING_APP,
        };
        if report.outcome != Outcome::Busy || waited >= limit {
            return Some(report);
        }
        sleep(LOOK_AGAIN);
        waited += LOOK_AGAIN;
    }
}

pub fn returned_from(config: &crate::cli::LaunchConfig) -> Option<PathBuf> {
    if config.scratch || config.data_dir_from_env || !finished(&config.data_dir) {
        return None;
    }
    Some(config.data_dir.parent()?.join(WEBUI_FOLDER))
}

pub fn tries_documents(data_dir: &Path) -> bool {
    let name = Direction::BackToApp.attempt();
    let mut report = saved(data_dir, name);
    let tried = report["documents"].as_u64().unwrap_or_default();
    if tried >= TRIES {
        return false;
    }
    if !report.is_object() {
        report = serde_json::json!({});
    }
    report["documents"] = (tried + 1).into();
    let private = ardia_fs::durable::Options::PLAIN.private();
    let bytes = report.to_string().into_bytes();
    if let Err(problem) = ardia_fs::durable::replace(&data_dir.join(name), &bytes, private) {
        log::warn!(
            "the earlier app's documents stay where they are, because the try couldn't be counted: {problem}"
        );
        return false;
    }
    true
}

pub fn ready(local: &Path, sealer: &dyn Sealer) -> bool {
    bring_back(local, sealer, std::thread::sleep).is_none_or(|report| {
        !matches!(
            report.outcome,
            Outcome::Failed | Outcome::Refused | Outcome::Busy
        )
    })
}

#[cfg(test)]
mod tests;
