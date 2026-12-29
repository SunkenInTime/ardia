use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ardia_fs::fs_modes::is_runnable_file;

use super::{linux_escape_exec, linux_parse_exec_command};
use crate::system_probe::LoginItem;

static LINUX_AUTOSTART_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
pub(crate) const LINUX_AUTOSTART_FILE: &str = "ardia.desktop";
const MAX_DESKTOP_ENTRY_BYTES: u64 = 64 * 1024;

fn linux_autostart_entry(exe: &Path) -> Option<String> {
    let raw = exe.to_str()?;
    let exec = linux_escape_exec(raw)?;
    Some(format!(
        "[Desktop Entry]\nType=Application\nName=Ardia\nExec={exec}\nIcon=ardia\nTerminal=false\nStartupNotify=false\nX-GNOME-Autostart-enabled=true\n"
    ))
}

fn linux_paths_match(actual: &Path, expected: &Path) -> bool {
    if !actual.is_absolute() {
        return false;
    }
    let (Ok(left), Ok(right)) = (
        std::fs::canonicalize(actual),
        std::fs::canonicalize(expected),
    ) else {
        return false;
    };
    left == right && is_runnable_file(&left)
}

fn linux_autostart_enabled(
    text: &str,
    expected_exe: &Path,
    starts_this_copy: impl Fn(&str) -> bool,
) -> bool {
    if text.len() as u64 > MAX_DESKTOP_ENTRY_BYTES || text.contains('\0') {
        return false;
    }
    let mut seen_entry = false;
    let mut in_entry = false;
    let mut is_application = false;
    let mut exec: Option<String> = None;
    let mut hidden = false;
    let mut gnome_disabled = false;
    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let content = line.trim_matches([' ', '\t']);
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        if content.starts_with('[') {
            if !content.ends_with(']') {
                return false;
            }
            let group = &content[1..content.len() - 1];
            let entry = group == "Desktop Entry";
            if entry && seen_entry {
                return false;
            }
            in_entry = entry;
            seen_entry |= entry;
            continue;
        }
        if !in_entry {
            if !seen_entry {
                return false;
            }
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return false;
        };
        let key = raw_key.trim_matches([' ', '\t']);
        if key.is_empty() || key.contains('[') {
            continue;
        }
        let value = raw_value.trim_matches([' ', '\t']);
        match key {
            "Type" => is_application = value == "Application",
            "Exec" => exec = linux_parse_exec_command(value),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "X-GNOME-Autostart-enabled" => {
                gnome_disabled = value.eq_ignore_ascii_case("false");
            }
            _ => {}
        }
    }
    seen_entry
        && is_application
        && !hidden
        && !gnome_disabled
        && exec.as_deref().is_some_and(|command| {
            linux_paths_match(Path::new(command), expected_exe) || starts_this_copy(command)
        })
}

pub(crate) fn read_desktop_entry(path: &Path) -> Option<String> {
    let mut options = OpenOptions::new();
    options.read(true).custom_flags(libc::O_NONBLOCK);
    let file = options.open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_DESKTOP_ENTRY_BYTES {
        return None;
    }
    let mut buf = Vec::new();
    file.take(MAX_DESKTOP_ENTRY_BYTES + 1)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.len() as u64 > MAX_DESKTOP_ENTRY_BYTES {
        return None;
    }
    String::from_utf8(buf).ok()
}

pub(crate) fn linux_login_item_in(
    autostart_dir: &Path,
    expected_exe: &Path,
    starts_this_copy: impl Fn(&str) -> bool,
) -> LoginItem {
    if expected_exe.to_str().and_then(linux_escape_exec).is_none() {
        return LoginItem::NotFound;
    }
    let path = autostart_dir.join(LINUX_AUTOSTART_FILE);
    match read_desktop_entry(&path) {
        Some(text) if linux_autostart_enabled(&text, expected_exe, starts_this_copy) => {
            LoginItem::Enabled
        }
        _ => LoginItem::NotRegistered,
    }
}

fn create_temp_autostart_file(autostart_dir: &Path) -> Option<(PathBuf, File)> {
    let pid = std::process::id();
    for _ in 0..16 {
        let seq = LINUX_AUTOSTART_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = autostart_dir.join(format!(".{LINUX_AUTOSTART_FILE}.{pid}.{seq}.tmp"));
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .mode(0o644)
            .custom_flags(libc::O_NOFOLLOW);
        match options.open(&path) {
            Ok(file) => return Some((path, file)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => {
                log::warn!("open-at-login: couldn't create staging desktop entry: {err}");
                return None;
            }
        }
    }
    log::warn!("open-at-login: couldn't allocate a unique staging desktop entry");
    None
}

pub(crate) fn linux_set_open_at_login_in(autostart_dir: &Path, exe: &Path, on: bool) -> bool {
    let target = autostart_dir.join(LINUX_AUTOSTART_FILE);
    if !on {
        return match std::fs::remove_file(&target) {
            Ok(()) => true,
            Err(err) if err.kind() == ErrorKind::NotFound => true,
            Err(err) => {
                log::warn!("open-at-login: couldn't remove desktop entry: {err}");
                false
            }
        };
    }
    let Ok(resolved_exe) = std::fs::canonicalize(exe) else {
        log::warn!("open-at-login: refusing nonexistent executable path for desktop entry");
        return false;
    };
    if !is_runnable_file(&resolved_exe) {
        log::warn!("open-at-login: refusing non-executable path for desktop entry");
        return false;
    }
    let Some(contents) = linux_autostart_entry(exe) else {
        log::warn!("open-at-login: refusing invalid executable path for desktop entry");
        return false;
    };
    if let Err(err) = std::fs::create_dir_all(autostart_dir) {
        log::warn!("open-at-login: couldn't create autostart folder: {err}");
        return false;
    }
    let Some((staging, mut file)) = create_temp_autostart_file(autostart_dir) else {
        return false;
    };
    let written = file
        .write_all(contents.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(err) = written {
        let _ = std::fs::remove_file(&staging);
        log::warn!("open-at-login: couldn't write desktop entry: {err}");
        return false;
    }
    if let Err(err) = std::fs::rename(&staging, &target) {
        let _ = std::fs::remove_file(&staging);
        log::warn!("open-at-login: couldn't install desktop entry: {err}");
        return false;
    }
    true
}
