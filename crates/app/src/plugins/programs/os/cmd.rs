use std::io::{self, Read};
use std::time::Duration;

use crate::plugins::os_fs::busy::{RETRY_DELAYS_MS, may_clear};

pub const LAUNCHER_LIMIT: usize = 8192;
pub(super) static LAUNCHER_IO: parking_lot::RwLock<()> = parking_lot::RwLock::new(());

pub fn read_bytes<R: Read>(
    mut open: impl FnMut() -> io::Result<(R, u64)>,
    mut pause: impl FnMut(Duration),
) -> io::Result<Vec<u8>> {
    let mut delays = RETRY_DELAYS_MS.into_iter();
    loop {
        let snapshot = LAUNCHER_IO.read();
        let result = open().and_then(|(reader, length)| {
            let mut bytes = Vec::with_capacity(LAUNCHER_LIMIT + 1);
            reader
                .take(LAUNCHER_LIMIT as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > LAUNCHER_LIMIT {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            Ok((bytes.len() as u64 == length).then_some(bytes))
        });
        drop(snapshot);
        let conflict = match result {
            Ok(Some(bytes)) => return Ok(bytes),
            Ok(None) => io::Error::other("launcher length changed while reading"),
            Err(error) if may_clear(&error) => error,
            Err(error) => return Err(error),
        };
        let Some(delay) = delays.next() else {
            return Err(conflict);
        };
        pause(Duration::from_millis(delay));
    }
}

pub const MARKER: &str = "@set \"ARDIA_LAUNCHER=";
const VERSION_FIRST: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const VERSION_REST: &str = "._+-";
const UNSAFE: [char; 8] = ['%', '"', '^', '&', '|', '<', '>', '!'];

pub fn safe_piece(text: &str) -> bool {
    !text.is_empty()
        && text != "."
        && text != ".."
        && text
            .chars()
            .all(|c| c.is_ascii() && !c.is_ascii_control() && !UNSAFE.contains(&c))
        && !text.contains(['/', '\\', ':'])
}

pub fn launchable(relative: &str) -> bool {
    relative.split('/').all(safe_piece)
}

pub fn is_version(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| VERSION_FIRST.contains(c))
        && chars.all(|c| VERSION_FIRST.contains(c) || VERSION_REST.contains(c))
}

const VERSION_CHARACTERS: &str =
    "0 1 2 3 4 5 6 7 8 9 a b c d e f g h i j k l m n o p q r s t u v w x y z . _ + -";
const NOT_FIRST: &str = ". _ + -";

pub fn climb(bin: &str, store: &str) -> Option<String> {
    let bin: Vec<&str> = bin.split('/').filter(|part| !part.is_empty()).collect();
    let store: Vec<&str> = store.split('/').filter(|part| !part.is_empty()).collect();
    let shared = bin
        .iter()
        .zip(&store)
        .take_while(|(here, there)| here.to_lowercase() == there.to_lowercase())
        .count();
    if shared == 0 {
        return None;
    }
    let down = &store[shared..];
    if !down.iter().all(|part| safe_piece(part)) {
        return None;
    }
    let steps: Vec<&str> = std::iter::repeat_n("..", bin.len() - shared)
        .chain(down.iter().copied())
        .collect();
    Some(steps.iter().map(|step| format!("{step}\\")).collect())
}

pub fn text(owner: &str, current: &str, rest: &str, climb: &str) -> Option<String> {
    let pieces: Vec<&str> = rest.split('/').collect();
    if !safe_piece(owner) || !pieces.iter().all(|piece| safe_piece(piece)) {
        return None;
    }
    let marker = format!("{owner}/{current}/{rest}");
    let program = pieces.join("\\");
    let plugin = format!("%~dp0{climb}{owner}");
    let pointer = format!("{plugin}\\{current}");
    Some(format!(
        "@setlocal DisableDelayedExpansion\r\n\
         {MARKER}{marker}\"\r\n\
         @set \"ARDIA_VERSION=\"\r\n\
         @set /p ARDIA_VERSION=<\"{pointer}\"\r\n\
         @if not defined ARDIA_VERSION exit /b 1\r\n\
         @setlocal EnableDelayedExpansion\r\n\
         @set \"ARDIA_REST=#!ARDIA_VERSION!\"\r\n\
         @for %%c in ({VERSION_CHARACTERS}) do @set \"ARDIA_REST=!ARDIA_REST:%%c=!\"\r\n\
         @if not \"!ARDIA_REST!\"==\"#\" exit /b 1\r\n\
         @for %%c in ({NOT_FIRST}) do @if \"!ARDIA_VERSION:~0,1!\"==\"%%c\" exit /b 1\r\n\
         @endlocal\r\n\
         @\"{plugin}\\%ARDIA_VERSION%\\{program}\" %*\r\n"
    ))
}

pub fn shadowing_extensions(listed: &str) -> Vec<String> {
    let listed = if listed.trim().is_empty() {
        ".COM;.EXE;.BAT;.CMD;.VBS;.VBE;.JS;.JSE;.WSF;.WSH;.MSC"
    } else {
        listed
    };
    let mut extensions: Vec<String> = listed
        .split(';')
        .map(str::trim)
        .filter(|extension| {
            extension.starts_with('.')
                && extension.len() > 1
                && !extension.eq_ignore_ascii_case(".cmd")
                && safe_piece(&extension[1..])
        })
        .map(str::to_ascii_lowercase)
        .collect();
    if !extensions.iter().any(|extension| extension == ".ps1") {
        extensions.push(".ps1".to_owned());
    }
    extensions
}

pub fn marker_of(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix(MARKER))?
        .strip_suffix('"')
}
