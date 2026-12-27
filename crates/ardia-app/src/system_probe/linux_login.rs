use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use ardia_fs::fs_modes::{KEEPS_EXECUTE_BITS, mode_of};

const LINUX_LAUNCHER_NAME: &str = "ardia-launch";
const LINUX_EXEC_RESERVED: &str = " \t\n\"'\\><~|&;$*?#()`=";
const LINUX_EXEC_QUOTED_ESCAPES: &str = "\"`$\\";

fn is_posix_absolute(path: &OsStr) -> bool {
    path.as_encoded_bytes().starts_with(b"/")
}

pub(crate) fn linux_is_flatpak(flatpak_id: Option<&OsStr>, flatpak_info_exists: bool) -> bool {
    flatpak_info_exists || flatpak_id.is_some_and(|id| !id.is_empty())
}

pub(crate) fn is_executable_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && (!KEEPS_EXECUTE_BITS || mode_of(&meta) & 0o111 != 0))
}

pub(crate) fn linux_login_executable(
    appimage: Option<&OsStr>,
    current_exe: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(appimage) = appimage.filter(|path| !path.is_empty() && is_posix_absolute(path)) {
        return Some(PathBuf::from(appimage));
    }
    let exe = current_exe?;
    if let Some(launcher) = exe.parent().map(|dir| dir.join(LINUX_LAUNCHER_NAME))
        && is_executable_file(&launcher)
    {
        return Some(launcher);
    }
    Some(exe.to_path_buf())
}

pub(crate) fn linux_autostart_dir(
    xdg_config_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<PathBuf> {
    if let Some(config) = xdg_config_home.filter(|dir| !dir.is_empty() && is_posix_absolute(dir)) {
        return Some(PathBuf::from(config).join("autostart"));
    }
    let home = home.filter(|dir| !dir.is_empty() && is_posix_absolute(dir))?;
    Some(PathBuf::from(home).join(".config").join("autostart"))
}

pub(crate) fn linux_escape_exec(path: &str) -> Option<String> {
    if path.is_empty()
        || !path.starts_with('/')
        || path.contains('=')
        || path.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
    {
        return None;
    }
    let mut argument = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch == '%' {
            argument.push_str("%%");
        } else {
            argument.push(ch);
        }
    }
    if !path.chars().any(|ch| LINUX_EXEC_RESERVED.contains(ch)) {
        return Some(argument);
    }
    let mut quoted = String::with_capacity(argument.len() + 2);
    quoted.push('"');
    for ch in argument.chars() {
        if LINUX_EXEC_QUOTED_ESCAPES.contains(ch) {
            quoted.push('\\');
        }
        quoted.push(ch);
    }
    quoted.push('"');
    let mut escaped = String::with_capacity(quoted.len());
    for ch in quoted.chars() {
        if ch == '\\' {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    Some(escaped)
}

fn unescape_desktop_string(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                's' => out.push(' '),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '\\' => out.push('\\'),
                _ => return None,
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn unescape_exec_field_codes(token: &str) -> Option<String> {
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            if chars.next() != Some('%') {
                return None;
            }
            out.push('%');
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

pub(crate) fn linux_parse_exec_executable(raw: &str) -> Option<String> {
    parse_exec(raw, |tail| {
        tail.split([' ', '\t'])
            .all(|arg| arg.is_empty() || matches!(arg, "%u" | "%U" | "%f" | "%F"))
    })
    .filter(|exe| exe.starts_with('/'))
}

pub(crate) fn parse_exec(raw: &str, accepts: impl FnOnce(&str) -> bool) -> Option<String> {
    if raw.is_empty() || raw.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return None;
    }
    let unescaped = unescape_desktop_string(raw)?;
    let trimmed = unescaped.trim_matches([' ', '\t']);
    if trimmed.is_empty() {
        return None;
    }
    let (token, tail) = if let Some(rest) = trimmed.strip_prefix('"') {
        let mut token = String::with_capacity(rest.len());
        let mut chars = rest.chars();
        let mut closed = false;
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    let esc = chars.next()?;
                    if !LINUX_EXEC_QUOTED_ESCAPES.contains(esc) {
                        return None;
                    }
                    token.push(esc);
                }
                '"' => {
                    closed = true;
                    break;
                }
                _ => token.push(ch),
            }
        }
        if !closed {
            return None;
        }
        let tail = chars.as_str();
        if !tail.is_empty() && !tail.starts_with([' ', '\t']) {
            return None;
        }
        (token, tail)
    } else {
        let split = trimmed.find([' ', '\t']).unwrap_or(trimmed.len());
        let token = &trimmed[..split];
        if token.chars().any(|ch| LINUX_EXEC_RESERVED.contains(ch)) {
            return None;
        }
        (token.to_owned(), &trimmed[split..])
    };
    if !accepts(tail) {
        return None;
    }
    let exe = unescape_exec_field_codes(&token)?;
    if exe.is_empty() || exe.contains('=') || exe.bytes().any(|byte| byte < 0x20 || byte == 0x7f) {
        return None;
    }
    Some(exe)
}

#[cfg(unix)]
#[path = "linux_login/unix.rs"]
pub(crate) mod autostart_fs;

#[cfg(all(test, unix))]
pub(crate) use autostart_fs::LINUX_AUTOSTART_FILE;
#[cfg(unix)]
pub(crate) use autostart_fs::{linux_login_item_in, linux_set_open_at_login_in};
