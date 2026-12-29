use std::io::{self, Read};
use std::path::Path;

use super::LEASES;
use crate::opened_file::{Links, Opened, is_link_error, open};
use crate::plugins::os_fs::{holder_still_running, parse_holder};

const LEASE_LIMIT: u64 = 128;

pub(in crate::plugins) fn is_leased(version_folder: &Path) -> bool {
    match std::fs::read_dir(version_folder.join(LEASES)) {
        Ok(entries) => any_live_lease(entries),
        Err(problem) => problem.kind() != io::ErrorKind::NotFound,
    }
}

pub(super) fn any_live_lease(
    entries: impl IntoIterator<Item = io::Result<std::fs::DirEntry>>,
) -> bool {
    any_lease_held(entries, holder_still_running)
}

pub(super) fn any_lease_held(
    entries: impl IntoIterator<Item = io::Result<std::fs::DirEntry>>,
    running: impl Fn(u32, Option<&str>) -> bool,
) -> bool {
    for entry in entries {
        let Ok(entry) = entry else {
            return true;
        };
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|p| *p > 0)
        else {
            continue;
        };
        if lease_text(open(&entry.path(), Links::Refuse)).map_or(true, |text| {
            text.is_some_and(|text| names_holder(&text, pid, &running))
        }) {
            return true;
        }
    }
    false
}

fn lease_text(opened: Opened) -> io::Result<Option<String>> {
    let file = match opened {
        Opened::File(file, meta) if meta.is_file() => file,
        Opened::Failed(problem) if !is_link_error(&problem) => return Err(problem),
        _ => return Ok(None),
    };
    let mut bytes = Vec::new();
    file.take(LEASE_LIMIT + 1).read_to_end(&mut bytes)?;
    Ok(String::from_utf8(bytes)
        .ok()
        .filter(|text| text.len() as u64 <= LEASE_LIMIT))
}

fn names_holder(text: &str, pid: u32, running: impl Fn(u32, Option<&str>) -> bool) -> bool {
    if text.trim().is_empty() {
        return running(pid, None);
    }
    parse_holder(text).is_some_and(|(named, token)| named == pid && running(pid, token))
}
