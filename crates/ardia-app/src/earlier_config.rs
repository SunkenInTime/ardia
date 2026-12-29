use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ardia_state::automation_rules::{HOOKS_FILE, HookSpec, approval_for, parse_hooks_text};
use ardia_state::persistence::DataDir;

use crate::cli::LaunchConfig;
use crate::config_theme::CONFIG_FILE;

const THEMES: &str = "themes";
const MAX_THEMES: usize = 200;

pub fn is_first_start(config: &LaunchConfig, instance: &crate::instance::InstanceLock) -> bool {
    instance.never_opened() && !config.scratch && !config.data_dir_from_env
}

pub fn bring_over_for_start(config: &LaunchConfig) {
    let earlier = crate::plugins::folders::earlier_config_folders();
    let today = crate::plugins::folders::config_dir_for(&config.data_dir, config.scratch);
    let copied = bring_over(&earlier, &today);
    if !copied.is_empty() {
        log::info!(
            "copied {} from an earlier version to {}",
            copied.join(", "),
            today.display()
        );
    }
}

pub fn bring_over(earlier: &[PathBuf], today: &Path) -> Vec<String> {
    let mut names: Vec<String> = theme_files(earlier)
        .into_iter()
        .take(MAX_THEMES)
        .map(|name| format!("{THEMES}/{name}"))
        .collect();
    names.extend([HOOKS_FILE.to_owned(), CONFIG_FILE.to_owned()]);
    names.retain(|name| match copy(earlier, today, name) {
        Ok(copied) => copied,
        Err(problem) => {
            log::warn!("{name} from an earlier version stays where it is: {problem}");
            false
        }
    });
    names
}

fn theme_files(earlier: &[PathBuf]) -> BTreeSet<String> {
    earlier
        .iter()
        .map(|folder| folder.join(THEMES))
        .filter(|themes| crate::adopt::real_dir(themes).unwrap_or(false))
        .filter_map(|themes| std::fs::read_dir(themes).ok())
        .flat_map(|entries| entries.flatten())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            name.strip_suffix(".json")
                .is_some_and(crate::config_theme::file_name)
        })
        .collect()
}

fn newest<'a>(earlier: &'a [PathBuf], name: &str) -> io::Result<Option<&'a PathBuf>> {
    let mut newest: Option<(SystemTime, &PathBuf)> = None;
    for folder in earlier {
        let path = folder.join(name);
        let inside = path.parent().unwrap_or(folder);
        if crate::adopt::real_dir(folder)?
            && crate::adopt::real_dir(inside)?
            && crate::adopt::regular_file(&path)?
        {
            let changed = std::fs::symlink_metadata(&path)?.modified()?;
            if newest.is_none_or(|(so_far, _)| changed > so_far) {
                newest = Some((changed, folder));
            }
        }
    }
    Ok(newest.map(|(_, folder)| folder))
}

fn copy(earlier: &[PathBuf], today: &Path, name: &str) -> io::Result<bool> {
    let Some(folder) = newest(earlier, name)? else {
        return Ok(false);
    };
    let bytes = crate::adopt::read_regular(folder, name)?;
    if name == HOOKS_FILE {
        only_what_waits_for_approval(&bytes).map_err(io::Error::other)?;
    }
    let (at, file) = match name.split_once('/') {
        Some((inner, file)) => (today.join(inner), file),
        None => (today.to_path_buf(), name),
    };
    DataDir::new(at)
        .create_new(file, &bytes)
        .map_err(io::Error::other)
}

fn starts_without_asking(hook: &HookSpec) -> bool {
    (hook.program.is_some() || hook.command.is_some()) && approval_for(hook).is_none()
}

fn only_what_waits_for_approval(hooks: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(hooks).map_err(|problem| problem.to_string())?;
    let read = parse_hooks_text(text);
    if !read.problems.is_empty() {
        return Err(read.problems.join("; "));
    }
    match read
        .hooks
        .iter()
        .filter(|hook| starts_without_asking(hook))
        .count()
    {
        0 => Ok(()),
        count => Err(format!(
            "{count} of its hooks would start a program or command without asking; copy it to the config folder yourself to use it"
        )),
    }
}

#[cfg(test)]
mod tests;
