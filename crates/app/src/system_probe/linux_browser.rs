use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use ::fs::fs_modes::is_runnable_file;

use crate::linux_update_kind::{MARKER_NAME, PackageManager, read_marker};
use crate::platform::linux_login::{autostart_fs::read_desktop_entry, parse_exec};

pub(super) fn installed() -> Option<PathBuf> {
    let Some(home) = data_home(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    ) else {
        warn_about_search_paths();
        return None;
    };
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let Some(path) = std::env::var_os("PATH") else {
        warn_about_search_paths();
        return None;
    };
    let exe = crate::control_peer::own_executable()?;
    let launch = crate::platform::relaunch::program(exe)?;
    if !matches_installation(
        Some(&home),
        std::env::split_paths(&dirs),
        &path,
        exe,
        &launch,
    ) {
        return None;
    }
    xdg_settings(&path)
}

pub(super) fn starts_this_copy(command: &str) -> bool {
    let Some(exe) = crate::control_peer::remembered_executable() else {
        return false;
    };
    let path = std::env::var_os("PATH").unwrap_or_default();
    crate::platform::relaunch::program(exe)
        .is_some_and(|launch| starts_copy(command, &path, exe, &launch))
}

fn starts_copy(command: &str, path: &OsStr, exe: &Path, launch: &Path) -> bool {
    program(command, path).is_some_and(|file| launches_copy(&file, exe, launch, nix_prefix(exe)))
}

fn nix_prefix(exe: &Path) -> Option<&Path> {
    exe.ancestors().nth(3).filter(|prefix| {
        prefix.join("lib/ardia/ardia") == exe
            && read_desktop_entry(&exe.with_file_name(MARKER_NAME))
                .is_some_and(|marker| read_marker(Some(marker.as_bytes())) == PackageManager::Nix)
    })
}

fn xdg_settings(path: &OsStr) -> Option<PathBuf> {
    let tool = std::env::split_paths(path)
        .map(|dir| dir.join("xdg-settings"))
        .find(|candidate| is_runnable_file(candidate))?;
    if !tool.is_absolute() {
        warn_about_search_paths();
        return None;
    }
    Some(tool)
}

fn data_home(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let dir = match xdg.filter(|value| !value.is_empty()) {
        Some(value) => PathBuf::from(value),
        None => Path::new(home?).join(".local/share"),
    };
    dir.is_absolute().then_some(dir)
}

fn warn_about_search_paths() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        log::warn!(
            "[system] Default browser unavailable. Use absolute directories in PATH, XDG_DATA_HOME and XDG_DATA_DIRS. Remove empty components, XDG wildcards and colons in XDG_DATA_HOME."
        );
    });
}

fn program(name: &str, path: &OsStr) -> Option<PathBuf> {
    let file = Path::new(name);
    if file.is_absolute() {
        return is_runnable_file(file).then(|| file.to_owned());
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    for dir in std::env::split_paths(path) {
        if !dir.is_absolute() {
            warn_about_search_paths();
            return None;
        }
        let candidate = dir.join(name);
        if is_runnable_file(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn unshadowed(dir: &Path, id: &str, depth: usize, remaining: &mut usize) -> bool {
    if depth == 0 {
        return false;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => return err.kind() == ErrorKind::NotFound,
    };
    for entry in entries {
        if *remaining == 0 {
            return false;
        }
        *remaining -= 1;
        let Ok(entry) = entry else { return false };
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        if name == id {
            return false;
        }
        let Ok(kind) = entry.file_type() else {
            return false;
        };
        if (kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()))
            && !unshadowed(&entry.path(), id, depth - 1, remaining)
        {
            return false;
        }
    }
    true
}

fn matches_installation(
    home: Option<&Path>,
    dirs: impl Iterator<Item = PathBuf>,
    path: &OsStr,
    exe: &Path,
    launch: &Path,
) -> bool {
    let id = crate::system_setup::desktop_id(None);
    let mut remaining = 8192;
    let mut earlier = std::collections::HashSet::new();
    let nix = nix_prefix(exe);
    let private_share = nix.map(|prefix| prefix.join("share"));
    let shared = dirs.filter(|dir| Some(dir) != private_share.as_ref());
    for dir in home.map(Path::to_owned).into_iter().chain(shared) {
        if !dir.is_absolute()
            || dir
                .as_os_str()
                .as_encoded_bytes()
                .iter()
                .any(|byte| b":*?[".contains(byte))
        {
            warn_about_search_paths();
            return false;
        }
        let applications = dir.join("applications");
        let file = applications.join(&id);
        if std::fs::symlink_metadata(&file).is_err_and(|err| err.kind() == ErrorKind::NotFound) {
            earlier.insert(applications);
            continue;
        }
        return read_desktop_entry(&file)
            .and_then(|text| browser_command(&text, path, Some(dir.as_path()) == home))
            .is_some_and(|command| launches_copy(&command, exe, launch, nix))
            && earlier
                .iter()
                .all(|root| unshadowed(root, &id, 32, &mut remaining));
    }
    false
}

fn browser_command(text: &str, path: &OsStr, local: bool) -> Option<PathBuf> {
    if text.contains(['\0', '\r']) {
        return None;
    }
    let mut lines = text
        .split_inclusive('\n')
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'));
    if lines.next()? != "[Desktop Entry]\n" {
        return None;
    }
    let mut fields = std::collections::HashMap::new();
    let mut in_entry = true;
    for record in lines {
        let raw = record.trim_end_matches('\n');
        let line = raw.trim_matches([' ', '\t']);
        if line.starts_with('[') {
            if raw != line || line == "[Desktop Entry]" || !line.ends_with(']') {
                return None;
            }
            in_entry = false;
        } else if in_entry {
            let (key, value) = line.split_once('=')?;
            let key = key.trim();
            let value = if local && key == "MimeType" {
                raw.strip_prefix("MimeType=")?
            } else {
                value.trim_matches([' ', '\t'])
            };
            if (key == "Exec" && (!raw.starts_with("Exec=") || !record.ends_with('\n')))
                || (raw.starts_with("Exec[") && !fields.contains_key("Exec"))
                || fields.insert(key, value).is_some()
            {
                return None;
            }
        } else if local && raw.starts_with("MimeType=") {
            return None;
        }
    }
    let types = fields.get("MimeType")?;
    let handles = |mime: &str| types.split(';').any(|item| item == mime);
    if fields.get("Type") != Some(&"Application")
        || ["Hidden", "DBusActivatable"].iter().any(|key| {
            fields
                .get(key)
                .is_some_and(|value| !value.eq_ignore_ascii_case("false"))
        })
        || !handles("x-scheme-handler/http")
        || !handles("x-scheme-handler/https")
        || (local
            && !in_entry
            && ![
                "text/html",
                "x-scheme-handler/about",
                "x-scheme-handler/unknown",
            ]
            .into_iter()
            .all(handles))
    {
        return None;
    }
    if let Some(try_exec) = fields.get("TryExec") {
        program(try_exec, path)?;
    }
    let raw = fields.get("Exec")?;
    let exe = parse_exec(raw, web_arguments)?;
    if raw.contains('\\')
        || raw.split_ascii_whitespace().next()? != exe
        || !Path::new(&exe).is_absolute()
    {
        return None;
    }
    program(&exe, path)
}

fn web_arguments(tail: &str) -> bool {
    let mut urls = 0;
    for arg in tail.split_ascii_whitespace() {
        if matches!(arg, "%u" | "%U") {
            urls += 1;
        } else if !browser_switch(arg) {
            return false;
        }
    }
    urls == 1
}

fn browser_switch(arg: &str) -> bool {
    matches!(
        arg,
        "--disable-gpu" | "--enable-wayland-ime" | "--enable-gpu-rasterization"
    ) || arg.split_once('=').is_some_and(|(name, value)| {
        matches!(
            name,
            "--ozone-platform"
                | "--ozone-platform-hint"
                | "--password-store"
                | "--wayland-text-input-version"
                | "--force-device-scale-factor"
                | "--enable-features"
                | "--disable-features"
        ) && !value.is_empty()
            && value
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || b"_-.,:".contains(&ch))
    })
}

fn launches_copy(command: &Path, exe: &Path, launch: &Path, nix: Option<&Path>) -> bool {
    let Ok(real) = command.canonicalize() else {
        return false;
    };
    if launch != exe.with_file_name("ardia-launch") {
        return launch.canonicalize().is_ok_and(|file| file == real);
    }
    if real == exe {
        return true;
    }
    if exe.file_name() != Some(OsStr::new("ardia")) || !is_runnable_file(exe) || launch.is_symlink()
    {
        return false;
    }
    real == launch
        || nix.is_some_and(|prefix| real == prefix.join("bin/ardia"))
        || crate::platform::ardia_launcher::launch_script(command).as_deref() == Some(launch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::ardia_launcher::fixtures::{installed_stub, packaged_stub};
    use crate::platform::linux_login::linux_escape_exec;
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn executable(path: &Path, body: &str) {
        fs::write(path, body).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn entry(command: &str) -> String {
        format!(
            "[Desktop Entry]\nType=Application\nName=Ardia\nExec={command} %U\nMimeType=x-scheme-handler/http;x-scheme-handler/https;\n"
        )
    }

    #[test]
    fn desktop_registration_never_depends_on_the_working_directory() {
        let home = Some(OsStr::new("/home/me"));
        for absent in [None, Some(OsStr::new(""))] {
            assert_eq!(
                data_home(absent, home),
                Some("/home/me/.local/share".into())
            );
        }
        assert_eq!(data_home(Some(OsStr::new("relative")), home), None);
        for invalid in [None, Some(OsStr::new("")), Some(OsStr::new("relative"))] {
            assert_eq!(data_home(None, invalid), None);
            assert_eq!(
                data_home(Some(OsStr::new("/data")), invalid),
                Some("/data".into())
            );
        }
    }

    #[test]
    fn open_at_login_is_on_exactly_when_the_saved_entry_starts_this_copy() {
        use crate::platform::linux_login::{
            LINUX_AUTOSTART_FILE, linux_login_executable, linux_login_item_in,
            linux_set_open_at_login_in,
        };
        use crate::system_probe::LoginItem;

        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let copy = |name: &str, stub: &str| {
            let prefix = base.join(name);
            let launch = crate::platform::ardia_launcher::fixtures::runtime(&prefix);
            let browser = launch.with_file_name("ardia");
            executable(&browser, &format!("#!/bin/sh\necho {name}\n"));
            executable(
                &launch,
                "#!/bin/sh\nexec \"$(dirname -- \"$(readlink -f -- \"$0\")\")/ardia\"\n",
            );
            fs::create_dir(prefix.join("bin")).unwrap();
            executable(&prefix.join("bin/ardia"), stub);
            (browser, launch, prefix.join("bin"))
        };
        let autostart = base.join("autostart");
        fs::create_dir(&autostart).unwrap();
        let file = autostart.join(LINUX_AUTOSTART_FILE);
        let (mut on, mut off) = (0, 0);
        for (name, stub) in [
            ("installed", installed_stub(&base.join("installed"))),
            ("packaged", packaged_stub().to_owned()),
        ] {
            let (exe, launcher, bin) = copy(name, &stub);
            let (other, other_launcher, other_bin) =
                copy(&format!("other-{name}"), packaged_stub());
            let links = base.join(format!("links-{name}"));
            fs::create_dir(&links).unwrap();
            for (link, target) in [
                ("ardia", bin.join("ardia")),
                ("browser", exe.clone()),
                ("launcher", launcher.clone()),
            ] {
                symlink(target, links.join(link)).unwrap();
            }
            let files = [
                exe.clone(),
                launcher.clone(),
                bin.join("ardia"),
                links.join("ardia"),
                links.join("browser"),
                links.join("launcher"),
                other,
                other_launcher,
                other_bin.join("ardia"),
                base.join("missing/ardia"),
            ];
            let commands: Vec<String> = files
                .iter()
                .map(|file| file.to_str().unwrap().to_owned())
                .chain(["ardia", "missing", "bin/ardia"].map(str::to_owned))
                .collect();
            for mode in [0o755, 0o644, 0o755] {
                fs::set_permissions(&launcher, fs::Permissions::from_mode(mode)).unwrap();
                let saved = linux_login_executable(None, Some(&exe)).unwrap();
                let launch =
                    crate::platform::relaunch::package_launcher(launcher.parent().unwrap())
                        .unwrap_or_else(|| exe.clone());
                for first in [&bin, &other_bin] {
                    let path = std::env::join_paths([
                        first.as_path(),
                        bin.as_path(),
                        Path::new("/usr/bin"),
                        Path::new("/bin"),
                    ])
                    .unwrap();
                    for command in &commands {
                        let mut login = std::process::Command::new(command);
                        login
                            .current_dir(bin.parent().unwrap())
                            .env("PATH", &path)
                            .stdout(std::process::Stdio::piped())
                            .stderr(std::process::Stdio::null());
                        let starts = !command.starts_with("bin/")
                            && crate::spawn::spawn(&mut login).is_ok_and(|child| {
                                child.wait_with_output().unwrap().stdout
                                    == format!("{name}\n").as_bytes()
                            });
                        fs::write(&file, entry(&linux_escape_exec_or_name(command))).unwrap();
                        let item = || {
                            linux_login_item_in(&autostart, &saved, |command| {
                                starts_copy(command, &path, &exe, &launch)
                            })
                        };
                        let case = format!("{command} with {mode:o} launcher and {first:?} first");
                        assert_eq!(item() == LoginItem::Enabled, starts, "{case}");
                        if starts {
                            on += 1;
                            assert!(linux_set_open_at_login_in(&autostart, &saved, false));
                            assert!(!file.exists(), "{case}");
                            assert_eq!(item(), LoginItem::NotRegistered, "{case}");
                        } else {
                            off += 1;
                        }
                    }
                }
            }
        }
        assert!(on > 40 && off > 40, "{on} on, {off} off");
    }

    fn linux_escape_exec_or_name(command: &str) -> String {
        linux_escape_exec(command).unwrap_or_else(|| command.to_owned())
    }

    #[test]
    fn ambiguous_search_roots_only_block_a_later_registration() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let exe = base.join("ardia");
        executable(&exe, "");
        fs::create_dir(base.join("applications")).unwrap();
        fs::write(
            base.join("applications/ardia.desktop"),
            entry(exe.to_str().unwrap()),
        )
        .unwrap();
        let eligible = |dirs: &[PathBuf]| {
            matches_installation(None, dirs.iter().cloned(), base.as_os_str(), &exe, &exe)
        };
        let missing = base.join("missing");
        assert!(eligible(&[missing.clone(), base.clone()]));
        assert!(!eligible(&[missing, PathBuf::new(), base.clone()]));
        for ambiguous in [
            PathBuf::new(),
            PathBuf::from("relative"),
            base.join("one:two"),
            base.join("share?"),
            base.join("share*"),
            base.join("share[12]"),
        ] {
            assert!(
                !eligible(&[ambiguous.clone(), base.clone()]),
                "{ambiguous:?}"
            );
            assert!(eligible(&[base.clone(), ambiguous]));
        }
    }

    #[test]
    fn a_desktop_alias_can_point_into_a_non_utf8_package_prefix() {
        use std::os::unix::ffi::OsStrExt;

        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let prefix = base.join(OsStr::from_bytes(b"prefix-\xff"));
        let launch = crate::platform::ardia_launcher::fixtures::runtime(&prefix);
        let browser = launch.with_file_name("ardia");
        fs::create_dir(prefix.join("bin")).unwrap();
        symlink("../lib/ardia/ardia-launch", prefix.join("bin/ardia")).unwrap();
        assert_eq!(
            crate::platform::ardia_launcher::installed_launcher(&browser).as_ref(),
            Some(&launch)
        );
        symlink(&prefix, base.join("alias")).unwrap();
        fs::create_dir(base.join("applications")).unwrap();
        let command = base.join("alias/bin/ardia");
        fs::write(
            base.join("applications/ardia.desktop"),
            entry(command.to_str().unwrap()),
        )
        .unwrap();
        assert!(matches_installation(
            Some(&base),
            std::iter::empty(),
            OsStr::new(""),
            &browser,
            &launch
        ));
    }

    #[test]
    fn lookup_skips_a_helper_that_only_others_can_execute() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first");
        fs::create_dir(&first).unwrap();
        let earlier = first.join("xdg-settings");
        let later = root.path().join("xdg-settings");
        executable(&earlier, "#!/bin/sh\nexit 0\n");
        executable(&later, "#!/bin/sh\nexit 0\n");
        fs::set_permissions(&earlier, fs::Permissions::from_mode(0o641)).unwrap();
        let path = std::env::join_paths([first.as_path(), root.path()]).unwrap();
        let selected = match crate::spawn::spawn(&mut std::process::Command::new(&earlier)) {
            Ok(mut child) => {
                assert!(child.wait().unwrap().success());
                earlier
            }
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::PermissionDenied);
                later
            }
        };
        assert_eq!(xdg_settings(&path).as_ref(), Some(&selected));
        assert_eq!(program("xdg-settings", &path), Some(selected));
    }

    #[test]
    fn executable_lookup_never_skips_a_caller_dependent_path() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let missing = dir.join("missing");
        for name in ["ardia", "try-exec"] {
            let exe = dir.join(name);
            executable(&exe, "");
            for component in ["", ".", "relative"] {
                let ambiguous = Path::new(component);
                let before = std::env::join_paths([&missing, ambiguous, dir]).unwrap();
                let after = std::env::join_paths([&missing, dir, ambiguous]).unwrap();
                assert_eq!(program(name, &before), None);
                assert_eq!(program(name, &after).as_deref(), Some(exe.as_path()));
                assert_eq!(
                    program(exe.to_str().unwrap(), &before).as_deref(),
                    Some(exe.as_path())
                );
            }
        }
    }

    #[test]
    fn only_an_absolute_launcher_opens_links_in_this_copy_across_caller_paths() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let a = base.join("a");
        let b = base.join("b");
        for dir in [&a, &b] {
            fs::create_dir(dir).unwrap();
            executable(
                &dir.join("ardia"),
                "#!/bin/sh\nprintf '%s\\n' \"$0\" \"$1\"\n",
            );
        }
        let exe = a.join("ardia");
        let applications = base.join("applications");
        fs::create_dir(&applications).unwrap();
        let url = "https://example.test/link";
        let a_first = std::env::join_paths([&a, &b]).unwrap();
        let b_first = std::env::join_paths([&b, &a]).unwrap();
        let open = |command: &str, path: &OsStr| {
            let mut caller = std::process::Command::new(command);
            caller
                .env("PATH", path)
                .arg(url)
                .stdout(std::process::Stdio::piped());
            let output = crate::spawn::spawn(&mut caller)
                .unwrap()
                .wait_with_output()
                .unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap()
        };
        for (command, second, eligible) in [
            ("ardia", b.join("ardia"), false),
            (exe.to_str().unwrap(), exe.clone(), true),
        ] {
            fs::write(applications.join("ardia.desktop"), entry(command)).unwrap();
            assert_eq!(
                open(command, &a_first),
                format!("{}\n{url}\n", exe.display())
            );
            assert_eq!(
                open(command, &b_first),
                format!("{}\n{url}\n", second.display())
            );
            for path in [&a_first, &b_first] {
                assert_eq!(
                    matches_installation(Some(&base), std::iter::empty(), path, &exe, &exe),
                    eligible,
                    "{command} with {path:?}"
                );
            }
        }
    }

    #[test]
    fn the_desktop_and_xdg_settings_must_resolve_the_same_first_word() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let other = dir.join("other");
        fs::create_dir(&other).unwrap();
        executable(&other.join("ardia"), "");
        executable(&dir.join("ardia"), "");
        let path = std::env::join_paths([&other, dir]).unwrap();
        let first = other.join("ardia");
        let valid = entry(first.to_str().unwrap());
        assert_eq!(browser_command(&valid, &path, true), Some(first.clone()));
        for name in [
            "\u{a0}ardia",
            r#""ardia""#,
            r#""ardia"extra"#,
            &format!(r#""{}""#, first.display()),
        ] {
            assert_eq!(browser_command(&entry(name), &path, true), None);
        }
        for key in [" Exec=", "Exec =", "Exec[de]=/bin/sh %U\nExec="] {
            let text = valid.replace("Exec=", key);
            assert_eq!(browser_command(&text, &path, true), None, "{key:?}");
        }
        let action = valid.clone() + "[Desktop Action New]\nExec=/other/ardia\n";
        assert_eq!(
            browser_command(
                &action.replace("[Desktop Action", " [Desktop Action"),
                &path,
                false
            ),
            None
        );
        assert_eq!(
            browser_command(&valid.replace("%U", r"--disable-gpu\s%U"), &path, false),
            None
        );
        assert_eq!(browser_command(&action, &path, false), Some(first));
    }

    #[test]
    fn a_local_entry_survives_each_xdg_mime_repair() {
        let root = tempfile::tempdir().unwrap();
        let browser = root.path().join("ardia");
        executable(&browser, "");
        let mut text = entry(browser.to_str().unwrap());
        for extra in [
            "text/html",
            "x-scheme-handler/about",
            "x-scheme-handler/unknown",
        ] {
            let (header, types) = text.split_once("MimeType=").unwrap();
            text = format!("{header}MimeType={extra};{types}");
            assert_eq!(
                browser_command(&text, root.path().as_os_str(), true).as_ref(),
                Some(&browser)
            );
        }
    }

    #[test]
    fn a_single_url_field_can_appear_on_either_side_of_display_switches() {
        for args in [
            "%U --ozone-platform=wayland",
            "--disable-gpu %u --enable-wayland-ime",
        ] {
            assert!(web_arguments(args), "{args}");
        }
        for args in [
            "%U --disable-gpu %u",
            "%u --data-dir=/other",
            "--disable-gpu",
        ] {
            assert!(!web_arguments(args), "{args}");
        }
    }

    #[test]
    fn xdg_open_must_find_the_main_group_and_read_its_exec_line() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().as_os_str();
        let browser = root.path().join("ardia");
        executable(&browser, "");
        let exec = format!("Exec={} %U\n", browser.display());
        let valid = entry(browser.to_str().unwrap()).replace(&exec, "") + &exec;
        for local in [false, true] {
            assert!(browser_command(&valid, path, local).is_some());
            for invalid in [
                valid.replace('\n', "\r\n"),
                valid.replace("%U\n", "%U\r\n"),
                valid.replace("[Desktop Entry]", "[Desktop Entry] "),
                valid.replace("[Desktop Entry]", " [Desktop Entry]"),
                valid.trim_end().to_owned(),
            ] {
                assert_eq!(browser_command(&invalid, path, local), None, "{invalid:?}");
            }
        }
    }

    #[test]
    fn the_first_entry_can_mask_but_never_borrow_a_lower_priority_installation() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let home = base.join("home");
        let system = base.join("system");
        let file = |dir: &Path| dir.join("applications/ardia.desktop");
        for dir in [&home, &system] {
            fs::create_dir_all(dir.join("applications")).unwrap();
            executable(&dir.join("ardia"), "");
        }
        let running = system.join("ardia");
        let matches = |paths: &[&Path]| {
            matches_installation(
                Some(&home),
                std::iter::once(system.clone()),
                &std::env::join_paths(paths).unwrap(),
                &running,
                &running,
            )
        };
        let valid = entry(running.to_str().unwrap());
        let action = valid.clone() + "[Desktop Action New]\nExec=/other/ardia\n";
        fs::write(file(&system), &action).unwrap();
        assert!(matches(&[&system]));
        assert!(matches(&[&home, &system]));
        let complete = action.replace(
            "MimeType=",
            "MimeType=text/html;x-scheme-handler/about;x-scheme-handler/unknown;",
        );
        fs::write(file(&home), &complete).unwrap();
        assert!(matches(&[&system]));
        let crlf = complete.replace('\n', "\r\n");
        for unsafe_entry in [
            action,
            crlf.replace("https;\r", "https\r"),
            crlf,
            valid.replace("MimeType=", "MimeType ="),
            valid.replace("MimeType=", " MimeType="),
            complete.replace("MimeType=", "MimeType= "),
        ] {
            fs::write(file(&home), &unsafe_entry).unwrap();
            assert!(!matches(&[&system]), "{unsafe_entry}");
        }
        let flags = "--ozone-platform=wayland --disable-gpu --enable-wayland-ime --wayland-text-input-version=3 --password-store=gnome-libsecret %u";
        fs::write(file(&home), valid.replace("%U", flags)).unwrap();
        assert!(matches(&[&system]));
        for bad in [
            entry("ardia"),
            entry(home.join("ardia").to_str().unwrap()),
            entry("/missing/ardia"),
            format!("{valid}Hidden=true"),
            format!("{valid}DBusActivatable=true"),
            format!("{valid}TryExec=missing"),
            format!("{valid}Exec=ardia %u"),
            valid.replace("https;", "ftp;"),
            valid.replace("http;", "ftp;"),
            valid.replace("Application", "Link"),
            valid.replace("%U", "%U %u"),
            valid.replace("%U", "--data-dir=/other %u"),
            valid.replace("%U", "--version %u"),
            valid.replace("%U", "--ozone-platform=%u %U"),
            valid.replace("%U", "%F"),
            valid.replace("%U", ""),
            format!("{valid}#{}", "a".repeat(65536)),
        ] {
            fs::write(file(&home), &bad).unwrap();
            assert!(!matches(&[&system]), "{:.100}", bad);
        }
        fs::remove_file(file(&home)).unwrap();
        symlink("gone", file(&home)).unwrap();
        assert!(!matches(&[&system]));
    }

    #[test]
    fn nested_lookup_shares_one_entry_limit_across_directories() {
        let root = tempfile::tempdir().unwrap();
        let sub = root.path().join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("other.desktop"), "").unwrap();
        let mut remaining = 2;
        assert!(unshadowed(root.path(), "ardia.desktop", 32, &mut remaining));
        assert_eq!(remaining, 0);
        assert!(!unshadowed(&sub, "ardia.desktop", 32, &mut remaining));
    }

    #[test]
    fn nested_launchers_can_shadow_only_a_later_data_directory() {
        for local in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let base = root.path().canonicalize().unwrap();
            let first = base.join("first");
            let later = base.join("later");
            let apps = first.join("applications");
            let exe = later.join("ardia");
            fs::create_dir_all(later.join("applications")).unwrap();
            executable(&exe, "");
            let valid = entry(exe.to_str().unwrap());
            fs::write(later.join("applications/ardia.desktop"), &valid).unwrap();
            let eligible = || {
                matches_installation(
                    local.then_some(first.as_path()),
                    (!local)
                        .then_some(first.clone())
                        .into_iter()
                        .chain([later.clone()]),
                    later.as_os_str(),
                    &exe,
                    &exe,
                )
            };
            assert!(eligible());
            for dir in ["sub", "a/b", "linked", ".hidden"] {
                let folder = apps.join(dir);
                if dir == "linked" {
                    fs::create_dir(base.join("other")).unwrap();
                    symlink(base.join("other"), &folder).unwrap();
                } else {
                    fs::create_dir_all(&folder).unwrap();
                }
                let shadow = folder.join("ardia.desktop");
                fs::write(&shadow, entry("/other/ardia")).unwrap();
                assert_eq!(eligible(), dir == ".hidden", "{dir}");
                fs::write(apps.join("ardia.desktop"), &valid).unwrap();
                assert!(eligible());
                fs::remove_file(apps.join("ardia.desktop")).unwrap();
                fs::remove_file(shadow).unwrap();
                assert!(eligible());
            }
            symlink(&apps, apps.join("loop")).unwrap();
            assert!(!eligible());
        }
    }

    #[test]
    fn a_nix_wrapper_cannot_register_itself_ahead_of_the_active_profile() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let store = base.join("store");
        let injected = store.join("share");
        let profile = base.join("profile");
        let user = base.join("user");
        let launcher = crate::platform::ardia_launcher::fixtures::runtime(&store);
        let exe = launcher.with_file_name("ardia");
        let marker = exe.with_file_name("package-manager");
        fs::create_dir(store.join("bin")).unwrap();
        let wrapper = store.join("bin/ardia");
        executable(&wrapper, packaged_stub());
        let register = |dir: &Path, target: &Path| {
            fs::create_dir_all(dir.join("applications")).unwrap();
            fs::write(
                dir.join("applications/ardia.desktop"),
                entry(&linux_escape_exec(target.to_str().unwrap()).unwrap()),
            )
            .unwrap();
        };
        register(&injected, &wrapper);
        let eligible = || {
            matches_installation(
                Some(&user),
                [injected.clone(), profile.clone()].into_iter(),
                store.join("bin").as_os_str(),
                &exe,
                &launcher,
            )
        };
        assert!(eligible());
        for contents in ["pacman\n", "nix  \n"] {
            fs::write(&marker, contents).unwrap();
            assert!(eligible(), "{contents:?}");
        }
        fs::write(&marker, "nix\n").unwrap();
        executable(&wrapper, "generated wrapper");
        assert!(!eligible());
        symlink(&injected, &profile).unwrap();
        assert!(eligible());
        fs::remove_file(&profile).unwrap();
        let other = base.join("other");
        executable(&other, "");
        register(&profile, &other);
        assert!(!eligible());
        register(&user, &wrapper);
        assert!(eligible());
    }

    #[test]
    fn the_packaged_launcher_and_integrated_image_identify_different_copies() {
        let root = tempfile::tempdir().unwrap();
        let prefix = &root.path().canonicalize().unwrap();
        for dir in ["bin", "lib/ardia", "applications"] {
            fs::create_dir_all(prefix.join(dir)).unwrap();
        }
        let exe = prefix.join("lib/ardia/ardia");
        let launcher = exe.with_file_name("ardia-launch");
        let wrapper = prefix.join("bin/ardia");
        let image = prefix.join("Ardia 100%.AppImage");
        for path in [&exe, &launcher, &image] {
            executable(path, "");
        }
        let matches = |target: &Path, command: &Path| {
            let exec = linux_escape_exec(command.to_str().unwrap()).unwrap();
            fs::write(prefix.join("applications/ardia.desktop"), entry(&exec)).unwrap();
            matches_installation(
                None,
                std::iter::once(prefix.to_owned()),
                prefix.join("bin").as_os_str(),
                &exe,
                target,
            )
        };
        symlink("../lib/ardia/ardia-launch", &wrapper).unwrap();
        assert!(matches(&launcher, &wrapper));
        fs::remove_file(&wrapper).unwrap();
        executable(&wrapper, packaged_stub());
        assert!(matches(&launcher, &wrapper));
        let alias = prefix.join("alias");
        symlink(prefix, &alias).unwrap();
        executable(&wrapper, &installed_stub(&alias));
        assert!(matches(&launcher, &alias.join("bin/ardia")));
        executable(&wrapper, &installed_stub(prefix));
        assert!(matches(&launcher, &wrapper));
        assert!(matches(&launcher, &exe));
        assert!(!matches(&image, &wrapper));
        assert!(!matches(&image, &exe));
        assert!(!matches(&image, &image));
        let plain = prefix.join("Ardia.AppImage");
        symlink(&image, &plain).unwrap();
        assert!(matches(&image, &plain));
        assert!(!matches(&launcher, &plain));
        executable(&wrapper, "#!/bin/sh\nexec /other/ardia \"$@\"\n");
        assert!(!matches(&launcher, &wrapper));
        let marker = exe.with_file_name("package-manager");
        fs::write(&marker, "nix\n").unwrap();
        executable(
            &wrapper,
            &format!(
                "#!/bin/sh\nexport QT_PLUGIN_PATH=/plugins\nexec {} \"$@\"\n",
                launcher.display()
            ),
        );
        assert!(matches(&launcher, &wrapper));
        assert!(!matches(&launcher, &plain));
        let moved = prefix.join("lib/ardia.old-42");
        fs::rename(exe.parent().unwrap(), &moved).unwrap();
        assert!(!matches(&launcher, &wrapper));
        crate::platform::ardia_launcher::fixtures::runtime(prefix);
        fs::write(&marker, "nix\n").unwrap();
        assert!(matches(&launcher, &wrapper));
        assert!(!matches(&moved.join("ardia-launch"), &wrapper));
        fs::remove_file(&image).unwrap();
        assert!(!matches(&image, &plain));
    }
}
