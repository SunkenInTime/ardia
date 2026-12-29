use std::path::Path;

use windows_registry::{CURRENT_USER, Type, Value};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

const ENVIRONMENT: &str = "Environment";
const PATH: &str = "Path";
const ADDED: &str = ".on-path";
const LONGEST: usize = 8_000;
const NOT_FOUND: i32 = 0x8007_0002_u32 as i32;

fn expanded(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        let after = &rest[start + 1..];
        let known = after
            .find('%')
            .and_then(|end| Some((end, std::env::var(&after[..end]).ok()?)));
        out.push_str(&rest[..start]);
        if let Some((end, value)) = known {
            out.push_str(&value);
            rest = &after[end + 1..];
        } else {
            out.push('%');
            rest = after;
        }
    }
    out + rest
}

fn plain(piece: &str) -> String {
    expanded(piece.trim().trim_matches('"'))
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn lists(list: &str, folder: &str) -> bool {
    list.split(';').any(|piece| plain(piece) == plain(folder))
}

fn with(list: &str, folder: &str) -> String {
    if list.is_empty() {
        folder.to_owned()
    } else if list.ends_with(';') {
        format!("{list}{folder};")
    } else {
        format!("{list};{folder}")
    }
}

fn without(list: &str, folder: &str) -> String {
    list.split(';')
        .filter(|piece| plain(piece) != plain(folder))
        .collect::<Vec<_>>()
        .join(";")
}

fn read(key: &str) -> windows_registry::Result<(String, Type)> {
    match CURRENT_USER
        .open(key)
        .and_then(|environment| environment.get_value(PATH))
    {
        Ok(value) => {
            let kind = value.ty();
            Ok((String::try_from(value)?, kind))
        }
        Err(problem) if problem.code().0 == NOT_FOUND => Ok((String::new(), Type::ExpandString)),
        Err(problem) => Err(problem),
    }
}

fn write(key: &str, list: &str, kind: Type) -> windows_registry::Result<()> {
    let mut value = Value::from(list);
    value.set_ty(kind);
    CURRENT_USER.create(key)?.set_value(PATH, &value)
}

fn announce() {
    let told =
        crate::counted::thread_under("ardia-search-path", crate::counted::token(), || unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                windows_sys::w!("Environment") as isize,
                SMTO_ABORTIFHUNG,
                1_000,
                std::ptr::null_mut(),
            );
        });
    if told.is_err() {
        log::debug!("open windows weren't told that PATH changed");
    }
}

fn settle(key: &str, bin: &Path, linked: bool) -> windows_registry::Result<bool> {
    let folder = crate::plugins::os_fs::strip_verbatim_str(&bin.to_string_lossy());
    let marker = bin.join(ADDED);
    let (list, kind) = read(key)?;
    if !matches!(kind, Type::String | Type::ExpandString) {
        log::warn!("this account's PATH isn't text, so the ardia command isn't added to it");
        return Ok(false);
    }
    if !linked {
        if !marker.exists() {
            return Ok(false);
        }
        let listed = lists(&list, &folder);
        if listed {
            write(key, &without(&list, &folder), kind)?;
        }
        let _ = std::fs::remove_file(&marker);
        return Ok(listed);
    }
    if marker.exists() || lists(&list, &folder) {
        return Ok(false);
    }
    let longer = with(&list, &folder);
    if folder.contains(';') || longer.encode_utf16().count() > LONGEST {
        log::warn!("the ardia command isn't added to PATH: PATH has no room for its folder");
        return Ok(false);
    }
    if let Err(problem) = std::fs::write(&marker, b"") {
        log::warn!("the ardia command isn't added to PATH, because that can't be noted: {problem}");
        return Ok(false);
    }
    if let Err(problem) = write(key, &longer, kind) {
        let _ = std::fs::remove_file(&marker);
        return Err(problem);
    }
    Ok(true)
}

pub fn tell_terminals(bin: &Path, linked: bool) {
    match settle(ENVIRONMENT, bin, linked) {
        Ok(true) => announce(),
        Ok(false) => {}
        Err(problem) => log::warn!("the ardia command can't be added to PATH: {problem}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestKey(String);

    impl TestKey {
        fn new(path: Option<(&str, Type)>) -> Self {
            let key = format!("Software\\ArdiaTests\\{}", uuid::Uuid::new_v4().simple());
            CURRENT_USER.create(&key).unwrap();
            if let Some((list, kind)) = path {
                write(&key, list, kind).unwrap();
            }
            Self(key)
        }

        fn path(&self) -> (String, Type) {
            read(&self.0).unwrap()
        }
    }

    impl Drop for TestKey {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    #[test]
    fn the_folder_joins_path_once_and_leaves_with_everything_else_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let before = r#"%USERPROFILE%\tools;"C:\With Space";;D:\x"#;
        let key = TestKey::new(Some((before, Type::ExpandString)));

        assert!(settle(&key.0, &bin, true).unwrap());
        let expected = format!("{before};{}", bin.display());
        assert_eq!(key.path(), (expected.clone(), Type::ExpandString));
        assert!(!settle(&key.0, &bin, true).unwrap());
        assert_eq!(key.path().0, expected);

        assert!(settle(&key.0, &bin, false).unwrap());
        assert_eq!(key.path(), (before.to_owned(), Type::ExpandString));
        assert!(!settle(&key.0, &bin, false).unwrap());
    }

    #[test]
    fn a_path_keeps_the_separators_it_ends_with() {
        for before in ["C:\\a", "C:\\a;", "C:\\a;;"] {
            let linked = with(before, "C:\\bin");
            assert!(lists(&linked, "C:\\bin"));
            assert_eq!(linked.ends_with(';'), before.ends_with(';'), "{linked}");
            assert_eq!(without(&linked, "C:\\bin"), before);
        }
    }

    #[test]
    fn someone_who_takes_it_off_path_or_added_it_first_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().to_path_buf();
        let key = TestKey::new(Some(("C:\\a", Type::String)));
        settle(&key.0, &bin, true).unwrap();
        write(&key.0, "C:\\a", Type::String).unwrap();
        assert!(!settle(&key.0, &bin, true).unwrap());
        assert_eq!(key.path(), ("C:\\a".to_owned(), Type::String));

        let other = tempfile::tempdir().unwrap();
        let theirs = format!(
            "{}\\;C:\\a",
            other.path().display().to_string().to_uppercase()
        );
        let key = TestKey::new(Some((&theirs, Type::String)));
        assert!(!settle(&key.0, other.path(), true).unwrap());
        assert!(!settle(&key.0, other.path(), false).unwrap());
        assert_eq!(key.path().0, theirs);
    }

    #[test]
    fn an_account_without_a_path_gets_one_and_a_full_one_stays_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let key = TestKey::new(None);
        assert!(settle(&key.0, dir.path(), true).unwrap());
        assert_eq!(key.path().0, dir.path().display().to_string());

        let other = tempfile::tempdir().unwrap();
        let full = "C:\\a;".repeat(LONGEST / 5);
        let key = TestKey::new(Some((&full, Type::String)));
        assert!(!settle(&key.0, other.path(), true).unwrap());
        assert_eq!(key.path().0, full);
    }

    #[test]
    fn folders_match_however_they_are_written() {
        let home = std::env::var("USERPROFILE").unwrap();
        assert!(lists(
            r#"C:\x;"%USERPROFILE%\Bin\""#,
            &format!("{home}\\bin")
        ));
        assert!(!lists("C:\\x;C:\\binary", "C:\\bin"));
        assert_eq!(expanded("%nope%\\a%"), "%nope%\\a%");
    }
}
