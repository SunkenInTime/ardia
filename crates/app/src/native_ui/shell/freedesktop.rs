use std::path::PathBuf;

const KEPT_IN_URIS: &[u8] = b"-_.~/";

pub(crate) fn percent_encoded(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for byte in bytes {
        if byte.is_ascii_alphanumeric() || KEPT_IN_URIS.contains(byte) {
            out.push(char::from(*byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn file_uri(path_bytes: &[u8]) -> String {
    format!("file://{}", percent_encoded(path_bytes))
}

pub(crate) fn trash_info(path_bytes: &[u8], deleted: &str) -> String {
    format!(
        "[Trash Info]\nPath={}\nDeletionDate={deleted}\n",
        percent_encoded(path_bytes)
    )
}

pub(crate) fn deletion_date(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> String {
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
}

pub(crate) fn trash_name(name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return name.to_owned();
    }
    let number = attempt + 1;
    match name.rfind('.').filter(|dot| *dot > 0) {
        Some(dot) => format!("{}.{number}{}", &name[..dot], &name[dot..]),
        None => format!("{name}.{number}"),
    }
}

pub(crate) fn home_trash(
    xdg_data_home: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let data = xdg_data_home
        .map(PathBuf::from)
        .filter(|data| data.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|home| home.is_absolute())
                .map(|home| home.join(".local/share"))
        })?;
    Some(data.join("Trash"))
}

#[cfg(unix)]
pub(crate) use on_unix::{NotTrashed, find_landed, local_deletion_date, trash_into};

#[cfg(unix)]
#[path = "freedesktop/unix.rs"]
mod on_unix;
