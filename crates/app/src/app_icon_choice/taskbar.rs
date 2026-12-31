use std::path::{Path, PathBuf};

use state::persistence::DataDir;

pub(super) fn file_name(id: &str) -> String {
    format!("app-icon-{id}.ico")
}

pub(super) fn write(dir: &DataDir, id: &str) -> Option<PathBuf> {
    let bytes = crate::app_icon_choice::taskbar_ico(id)?;
    let name = file_name(id);
    dir.write_atomic(&name, &bytes)
        .inspect_err(|problem| {
            log::warn!("[app-icon] couldn't save the {id} taskbar icon: {problem}");
        })
        .ok()?;
    dir.path(&name).ok()
}

pub(super) fn default_icon_for(executable: &Path) -> PathBuf {
    let bundled = executable.with_file_name("Ardia.ico");
    if bundled.is_file() {
        bundled
    } else {
        executable.to_path_buf()
    }
}

pub(super) fn same_path_icase(left: &str, right: &str) -> bool {
    let norm = |raw: &str| {
        let s = raw.trim();
        s.strip_prefix(r"\\?\").unwrap_or(s).replace('/', "\\")
    };
    norm(left).eq_ignore_ascii_case(&norm(right))
}

pub(super) fn same_path(left: &Path, right: &Path) -> bool {
    let lhs = std::fs::canonicalize(left).unwrap_or_else(|_| left.to_path_buf());
    let rhs = std::fs::canonicalize(right).unwrap_or_else(|_| right.to_path_buf());
    same_path_icase(&lhs.to_string_lossy(), &rhs.to_string_lossy())
}

pub(super) fn shortcut_matches(
    shortcut_app_id: Option<&str>,
    shortcut_target: Option<&Path>,
    expected_app_id: &str,
    expected_exe: &Path,
) -> bool {
    if let Some(app_id) = shortcut_app_id.filter(|id| !id.is_empty()) {
        return app_id.eq_ignore_ascii_case(expected_app_id);
    }
    shortcut_target.is_some_and(|target| same_path(target, expected_exe))
}

pub(super) fn shortcut_dirs_from(
    programs: Option<PathBuf>,
    roaming_app_data: Option<PathBuf>,
    desktop: Option<PathBuf>,
) -> Vec<PathBuf> {
    let pinned = roaming_app_data.map(|r| {
        r.join("Microsoft")
            .join("Internet Explorer")
            .join("Quick Launch")
            .join("User Pinned")
            .join("TaskBar")
    });
    [programs, pinned, desktop].into_iter().flatten().collect()
}
