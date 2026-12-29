use std::path::{Path, PathBuf};

mod moves;

use moves::{Moves, real_sealed_folders, sync_folders};

pub const MARKER_FILE: &str = "linux-webui-imported.json";
pub const MOVING_FILE: &str = "linux-webui-import.moving";
pub const DOCUMENTS_DIR: &str = "Ardia";
pub const HOST_PROFILE: &str = "Default";
pub const WEBUI_SESSION: &str = "linux-session.json";
pub const SESSION: &str = "session.json";
pub const UNSTAMPED_SESSION_VERSION: u64 = 9;
pub const STAGING_DIR: &str = ".linux-webui-import";
pub const KEPT_ASIDE_PREFIX: &str = "before-linux-webui-import-";
pub const DOCUMENTS: &[&str] = &[
    WEBUI_SESSION,
    "onboarding.json",
    "release-notes.json",
    "air-traffic.json",
    "link-sources.json",
    "omnibox-redirects.json",
    "bookmarks-cache.json",
    "shared-folders.json",
    "pins-backup.json",
    "bangs.txt",
    "sync.json",
    "sync-state.nns",
    "sync-journal.nns",
    "sync-extensions.json",
    "plugins.json",
    "live.canonical.json",
    "live.json",
    "imported-bookmarks.json",
    "download-moves.json",
    "downloads.json",
    "extensions-load-health.json",
    "report-draft.json",
    "telemetry.json",
    "telemetry-queue.json",
    "telemetry-daily.json",
    "automation-approvals.json",
];
pub const MAX_FILES: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Earlier {
    pub app: &'static str,
    pub folder: &'static [&'static str],
    pub session: &'static str,
    pub sealed: &'static [&'static str],
    pub marker: &'static str,
    pub moving: &'static str,
    pub staging: &'static str,
    pub kept_aside: &'static str,
}

pub const LINUX: Earlier = Earlier {
    app: "Linux",
    folder: &[HOST_PROFILE, DOCUMENTS_DIR],
    session: WEBUI_SESSION,
    sealed: &[],
    marker: MARKER_FILE,
    moving: MOVING_FILE,
    staging: STAGING_DIR,
    kept_aside: KEPT_ASIDE_PREFIX,
};

pub const WINDOWS: Earlier = Earlier {
    app: "Windows",
    folder: &[],
    session: SESSION,
    sealed: &["Sync", "Secrets"],
    marker: "windows-webui-imported.json",
    moving: "windows-webui-import.moving",
    staging: ".windows-webui-import",
    kept_aside: "before-windows-webui-import-",
};

impl Earlier {
    pub fn documents_of(&self, root: &Path) -> PathBuf {
        self.folder
            .iter()
            .fold(root.to_path_buf(), |at, part| at.join(part))
    }

    fn relative(&self, name: &str) -> String {
        let mut parts = self.folder.to_vec();
        parts.push(name);
        parts.join("/")
    }

    fn carries(&self, name: &str) -> bool {
        name == self.session || (name != WEBUI_SESSION && importable(name))
    }

    fn places(&self, name: &str) -> bool {
        name == SESSION
            || (name != WEBUI_SESSION && importable(name))
            || name.split_once('/').is_some_and(|(folder, file)| {
                self.sealed.contains(&folder)
                    && file.ends_with(".dpapi")
                    && !file.contains(['/', '\\'])
            })
    }

    fn target_name<'a>(&self, name: &'a str) -> &'a str {
        if name == self.session { SESSION } else { name }
    }

    pub fn has_valid_marker(&self, data_dir: &Path) -> bool {
        crate::adopt::read_regular(data_dir, self.marker)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|marker| marker["importedAt"].as_u64().is_some())
    }
}
pub const TELEMETRY_CONSENT: &str = "telemetry.json";
pub const TELEMETRY_DOCUMENTS: &[&str] = &[
    TELEMETRY_CONSENT,
    "telemetry-queue.json",
    "telemetry-daily.json",
];
pub const MAX_FILE: u64 = 64 * 1024 * 1024;
pub const MAX_TOTAL: u64 = 512 * 1024 * 1024;
pub const IMPORTS: &str = "linux_webui_imports";
pub const IMPORT_FAILURES: &str = "linux_webui_import_failures";

#[derive(Debug, PartialEq, Eq)]
pub enum Imported {
    AlreadyImported,
    NothingToImport,
    Done {
        files: usize,
        kept_aside: Option<PathBuf>,
    },
}

#[derive(Debug)]
pub enum Failure {
    Untouched(std::io::Error),
    Unfinished(std::io::Error),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Untouched(problem) => write!(f, "{problem}"),
            Failure::Unfinished(problem) => write!(
                f,
                "{problem} after documents had started to move, so the next start finishes the import"
            ),
        }
    }
}

pub fn documents_of(engine_dir: &Path) -> PathBuf {
    LINUX.documents_of(engine_dir)
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit())
}

pub fn importable(name: &str) -> bool {
    DOCUMENTS.contains(&name)
        || name
            .strip_prefix("pins-backup-")
            .and_then(|rest| rest.strip_suffix(".json"))
            .is_some_and(|rest| match rest.split_once('-') {
                Some((stamp, sequence)) => digits(stamp) && digits(sequence),
                None => digits(rest),
            })
}

pub fn target_name(name: &str) -> &str {
    if name == WEBUI_SESSION { SESSION } else { name }
}

pub fn overlapping(engine_dir: &Path, data_dir: &Path) -> bool {
    let engine = crate::cli::resolved_folder(engine_dir);
    let data = crate::cli::resolved_folder(data_dir);
    engine.starts_with(&data) || data.starts_with(&engine)
}

fn invalid(message: String) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message)
}

pub type Hook<'a> = &'a dyn Fn(usize) -> std::io::Result<()>;

pub fn import(engine_dir: &Path, data_dir: &Path, stamp: u128) -> Result<Imported, Failure> {
    import_with(&LINUX, engine_dir, data_dir, stamp, &|_| Ok(()))
}

pub fn import_with(
    earlier: &Earlier,
    engine_dir: &Path,
    data_dir: &Path,
    stamp: u128,
    hook: Hook<'_>,
) -> Result<Imported, Failure> {
    let moving = data_dir.join(earlier.moving);
    if earlier.has_valid_marker(data_dir) {
        let _ = std::fs::remove_file(&moving);
        return Ok(Imported::AlreadyImported);
    }
    if let Some(resumed) = resume(earlier, data_dir, hook) {
        return resumed;
    }
    let interrupted = std::fs::symlink_metadata(&moving).is_ok();
    let failed = |problem| {
        if interrupted {
            Failure::Unfinished(problem)
        } else {
            Failure::Untouched(problem)
        }
    };
    if let Ok(meta) = std::fs::symlink_metadata(data_dir.join(earlier.marker)) {
        let unusable = if meta.is_file() {
            crate::adopt::read_regular(data_dir, earlier.marker).err()
        } else {
            Some(invalid(format!(
                "{} isn't a plain file, so the import couldn't record that it finished",
                earlier.marker
            )))
        };
        if let Some(problem) = unusable {
            return Err(failed(problem));
        }
    }
    let source = earlier.documents_of(engine_dir);
    let found = (|| {
        let mut at = engine_dir.to_path_buf();
        for part in earlier.folder {
            at.push(part);
            if !crate::adopt::real_dir(&at)? {
                return Ok::<bool, std::io::Error>(false);
            }
        }
        crate::adopt::regular_file(&source.join(earlier.session))
    })()
    .map_err(failed)?;
    if !found && interrupted {
        return Err(Failure::Unfinished(invalid(format!(
            "{} is gone",
            source.display()
        ))));
    }
    if !found {
        return Ok(Imported::NothingToImport);
    }
    if overlapping(engine_dir, data_dir) {
        return Err(Failure::Untouched(invalid(format!(
            "{} and {} overlap, so neither can be carried into the other",
            engine_dir.display(),
            data_dir.display()
        ))));
    }
    real_sealed_folders(earlier, data_dir).map_err(failed)?;
    let staging = data_dir.join(earlier.staging);
    let files = match stage(earlier, engine_dir, data_dir, &staging) {
        Ok(files) => files,
        Err(problem) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(failed(problem));
        }
    };
    let mut in_the_way = Vec::new();
    for name in &files {
        if there(&data_dir.join(name)).map_err(failed)? {
            in_the_way.push(name.clone());
        }
    }
    let moves = Moves {
        stamp: stamp as u64,
        files,
        in_the_way,
        undoable: !interrupted,
        originals_aside: false,
        unsaved: false,
    };
    if let Err(problem) = moves.save(earlier, data_dir) {
        if !interrupted {
            let _ = std::fs::remove_file(&moving);
            let _ = std::fs::remove_dir_all(&staging);
        }
        return Err(failed(problem));
    }
    moves.run(earlier, data_dir, false, hook)
}

pub fn resume(
    earlier: &Earlier,
    data_dir: &Path,
    hook: Hook<'_>,
) -> Option<Result<Imported, Failure>> {
    if earlier.has_valid_marker(data_dir) {
        return None;
    }
    let mut moves = match Moves::read(earlier, data_dir) {
        Ok(moves) => moves?,
        Err(problem) => return Some(Err(Failure::Unfinished(problem))),
    };
    match moves.whole(earlier, data_dir) {
        Ok(true) => return Some(moves.run(earlier, data_dir, true, hook)),
        Ok(false) => {}
        Err(problem) => return Some(Err(Failure::Unfinished(problem))),
    }
    if !moves.undoable {
        return None;
    }
    let mut step = 0;
    let mut next = || {
        step += 1;
        hook(step)
    };
    match moves.undo(earlier, data_dir, &mut next) {
        Ok(()) => log::warn!("a stopped import lost a copy, so everything was put back"),
        Err(problem) => return Some(Err(Failure::Unfinished(problem))),
    }
    None
}

fn there(path: &Path) -> std::io::Result<bool> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(problem) if matches!(problem.kind(), NotFound | NotADirectory) => Ok(false),
        Err(problem) => Err(problem),
    }
}

fn stage(
    earlier: &Earlier,
    engine_dir: &Path,
    data_dir: &Path,
    staging: &Path,
) -> std::io::Result<Vec<String>> {
    match std::fs::remove_dir_all(staging) {
        Err(problem) if problem.kind() != std::io::ErrorKind::NotFound => return Err(problem),
        _ => {}
    }
    std::fs::create_dir_all(data_dir)?;
    std::fs::create_dir(staging)?;
    let keeps_telemetry = std::fs::symlink_metadata(data_dir.join(TELEMETRY_CONSENT)).is_ok();
    let mut names = Vec::new();
    for entry in std::fs::read_dir(earlier.documents_of(engine_dir))? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let carried = earlier.carries(&name)
            && !(keeps_telemetry && TELEMETRY_DOCUMENTS.contains(&name.as_str()));
        if carried && entry.file_type()?.is_file() {
            names.push(name);
        }
    }
    for folder in earlier.sealed {
        let at = earlier.documents_of(engine_dir).join(folder);
        if !crate::adopt::real_dir(&at)? {
            continue;
        }
        std::fs::create_dir(staging.join(folder))?;
        for entry in std::fs::read_dir(&at)? {
            let entry = entry?;
            if let Ok(name) = entry.file_name().into_string()
                && name.ends_with(".dpapi")
                && entry.file_type()?.is_file()
            {
                names.push(format!("{folder}/{name}"));
            }
        }
    }
    if names.len() > MAX_FILES {
        return Err(invalid(format!(
            "more than {MAX_FILES} documents to carry over"
        )));
    }
    names.sort();
    let mut budget = MAX_TOTAL;
    for name in &names {
        let (file, _) = crate::adopt::open_regular(engine_dir, &earlier.relative(name))?;
        copy_bounded(
            file,
            name,
            &staging.join(earlier.target_name(name)),
            &mut budget,
        )?;
    }
    stamp_session(&staging.join(SESSION))?;
    sync_folders(earlier, staging)?;
    Ok(names
        .iter()
        .map(|name| earlier.target_name(name).to_owned())
        .collect())
}

fn copy_bounded(
    source: std::fs::File,
    name: &str,
    to: &Path,
    budget: &mut u64,
) -> std::io::Result<()> {
    use std::io::Read;
    let cap = MAX_FILE.min(*budget);
    let mut copy = crate::adopt::create_new(to)?;
    let copied = std::io::copy(&mut source.take(cap + 1), &mut copy)?;
    if copied > cap {
        return Err(invalid(format!("{name} is larger than an import carries")));
    }
    *budget -= copied;
    copy.sync_all()
}

fn stamp_session(path: &Path) -> std::io::Result<()> {
    let mut bytes = std::fs::read(path)?;
    let mut session: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|problem| invalid(format!("{WEBUI_SESSION} isn't JSON: {problem}")))?;
    if let Some(fields) = session.as_object_mut()
        && !fields.contains_key("version")
    {
        fields.insert("version".into(), UNSTAMPED_SESSION_VERSION.into());
        bytes = serde_json::to_vec(&session)?;
        ardia_fs::durable::replace(path, &bytes, ardia_fs::durable::Options::PLAIN.private())?;
    }
    ardia_state::persistence::session::usable_session(&bytes)
        .map(drop)
        .map_err(|problem| {
            invalid(format!(
                "this app wouldn't open the earlier session ({problem})"
            ))
        })
}

pub fn has_valid_marker(data_dir: &Path) -> bool {
    [LINUX, WINDOWS]
        .iter()
        .any(|earlier| earlier.has_valid_marker(data_dir))
}

fn count_for_start(config: &crate::cli::LaunchConfig, field: &'static str) {
    if let Some(pending) = crate::adopt::PendingCounts::for_start(&config.data_dir)
        && let Err(problem) = pending.record(field)
    {
        log::warn!("couldn't keep the {field} count: {problem}");
    }
}

pub fn import_for_start(config: &crate::cli::LaunchConfig) -> Result<(), String> {
    if let Some(root) = crate::webui_return::returned_from(config) {
        let data_dir = &config.data_dir;
        let half_moved = std::fs::symlink_metadata(data_dir.join(WINDOWS.moving)).is_ok();
        if !half_moved
            && !WINDOWS.has_valid_marker(data_dir)
            && !crate::webui_return::tries_documents(data_dir)
        {
            return Ok(());
        }
        return import_earlier(config, &WINDOWS, Some(&root));
    }
    import_earlier(config, &LINUX, config.kept_engine_dir.as_deref())
}

fn import_earlier(
    config: &crate::cli::LaunchConfig,
    earlier: &Earlier,
    root: Option<&Path>,
) -> Result<(), String> {
    let app = earlier.app;
    let stopped = |problem: Failure| {
        count_for_start(config, IMPORT_FAILURES);
        Err(format!(
            "Ardia didn't start because an import of the earlier {app} app's documents into {} stopped halfway: {problem}",
            config.data_dir.display()
        ))
    };
    let data_dir = &config.data_dir;
    let source = root.map_or_else(
        || "the copies an earlier start prepared".to_owned(),
        |root| earlier.documents_of(root).display().to_string(),
    );
    let imported = match root {
        Some(root) => import_with(earlier, root, data_dir, crate::adopt::now_ms(), &|_| Ok(())),
        None => match resume(earlier, data_dir, &|_| Ok(())) {
            Some(resumed) => resumed,
            None if there(&data_dir.join(earlier.moving)).unwrap_or(true)
                && !earlier.has_valid_marker(data_dir) =>
            {
                Err(Failure::Unfinished(invalid(format!(
                    "the earlier {app} app's profile is gone"
                ))))
            }
            None => return Ok(()),
        },
    };
    match imported {
        Ok(Imported::Done { files, kept_aside }) => {
            log::info!(
                "carried {files} documents of the earlier {app} app over from {source}{}",
                kept_aside
                    .map(|aside| format!(", keeping what was here in {}", aside.display()))
                    .unwrap_or_default()
            );
            count_for_start(config, IMPORTS);
            Ok(())
        }
        Ok(Imported::AlreadyImported | Imported::NothingToImport) => Ok(()),
        Err(Failure::Untouched(problem)) => {
            log::error!(
                "couldn't carry the earlier {app} app's documents over from {source}; nothing changed and the next start tries again: {problem}"
            );
            count_for_start(config, IMPORT_FAILURES);
            Ok(())
        }
        Err(problem) => stopped(problem),
    }
}

#[cfg(test)]
pub(crate) mod tests;
