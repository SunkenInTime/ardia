use std::path::Path;

use ardia_state::air_traffic::LinkSource;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

const NOT_AN_APP: [&str; 6] = [
    "applicationframehost.exe",
    "explorer.exe",
    "openwith.exe",
    "searchhost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
];

pub fn current_sender() -> LinkSource {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &raw mut pid) };
    if pid == 0 || pid == std::process::id() {
        return LinkSource::default();
    }
    i32::try_from(pid)
        .ok()
        .and_then(crate::platform::app_icons::program_of)
        .map(|program| source_of(&program))
        .unwrap_or_default()
}

fn source_of(program: &str) -> LinkSource {
    let path = Path::new(program);
    let Some(file) = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .filter(|name| !NOT_AN_APP.contains(&name.as_str()))
    else {
        return LinkSource::default();
    };
    LinkSource {
        bundle_id: Some(file),
        app_name: described(program).or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        }),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn described(program: &str) -> Option<String> {
    let path = wide(program);
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut()) };
    if size == 0 {
        return None;
    }
    let mut block = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(path.as_ptr(), 0, size, block.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let value = |key: &str| {
        let mut found = std::ptr::null_mut();
        let mut length = 0u32;
        let key = wide(key);
        let read = unsafe {
            VerQueryValueW(
                block.as_ptr().cast(),
                key.as_ptr(),
                &raw mut found,
                &raw mut length,
            )
        };
        (read != 0 && !found.is_null() && length > 0).then_some((found, length as usize))
    };
    let (languages, bytes) = value(r"\VarFileInfo\Translation")?;
    if bytes < 4 {
        return None;
    }
    let [language, page] = unsafe { std::ptr::read_unaligned(languages.cast::<[u16; 2]>()) };
    let (name, units) = value(&format!(
        r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"
    ))?;
    let name = unsafe { std::slice::from_raw_parts(name.cast::<u16>(), units) };
    let name = String::from_utf16_lossy(name);
    let name = name.trim_matches(['\0', ' ']);
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(program: &str) -> String {
        format!(
            r"{}\System32\{program}",
            std::env::var("SystemRoot").unwrap()
        )
    }

    #[test]
    fn a_link_names_the_program_it_came_from_as_people_know_it() {
        let command = source_of(&system("CMD.exe"));
        assert_eq!(command.bundle_id.as_deref(), Some("cmd.exe"));
        assert!(
            command
                .app_name
                .is_some_and(|name| name.len() > 3 && !name.contains('\0'))
        );
        let unknown = source_of(r"C:\not here\Slack.exe");
        assert_eq!(unknown.app_name.as_deref(), Some("Slack"));
        assert_eq!(unknown.bundle_id.as_deref(), Some("slack.exe"));
    }

    #[test]
    fn the_shell_itself_is_no_source() {
        assert_eq!(source_of(r"C:\Windows\explorer.exe"), LinkSource::default());
    }
}
