pub const MAX_PATH_BYTES: usize = 1024;
pub const MAX_NAME_BYTES: usize = 255;

pub fn path_problem(value: &str) -> Option<String> {
    if value.is_empty() {
        return Some("a path is a non-empty string".into());
    }
    if !value.starts_with('/') {
        return Some(format!("{} isn't an absolute path", clipped(value, 80)));
    }
    if value.contains(['\0', '\r', '\n']) {
        return Some("a path can't hold a NUL or a line break".into());
    }
    if value.len() > MAX_PATH_BYTES {
        return Some(format!("a path is at most {MAX_PATH_BYTES} bytes"));
    }
    if value.split('/').any(|part| part == "." || part == "..") {
        return Some("a path can't step through . or ..".into());
    }
    None
}

pub fn clipped(text: &str, units: usize) -> String {
    String::from_utf16_lossy(&text.encode_utf16().take(units).collect::<Vec<u16>>())
}

fn is_newline(c: char) -> bool {
    matches!(
        c,
        '\u{000A}' | '\u{000B}' | '\u{000C}' | '\u{000D}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

pub fn well_formed(value: &str) -> Result<String, &'static str> {
    if value.is_empty() {
        return Err("notAbsolute");
    }
    if value.contains('\0') || value.chars().any(is_newline) {
        return Err("badCharacters");
    }
    if !value.starts_with('/') {
        return Err("notAbsolute");
    }
    if value.len() > MAX_PATH_BYTES {
        return Err("tooLong");
    }
    if value.split('/').any(|part| part == "." || part == "..") {
        return Err("traversal");
    }
    let mut path = value;
    while path.len() > 1 && path.ends_with('/') {
        path = &path[..path.len() - 1];
    }
    Ok(path.to_owned())
}

pub fn parent_of(path: &str) -> String {
    match path.rfind('/') {
        Some(0) | None => "/".into(),
        Some(at) => path[..at].to_owned(),
    }
}

pub fn last_of(path: &str) -> String {
    path.rsplit('/').next().unwrap_or_default().to_owned()
}

pub fn join(folder: &str, name: &str) -> String {
    if folder.ends_with('/') {
        format!("{folder}{name}")
    } else {
        format!("{folder}/{name}")
    }
}

pub fn fit_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_BYTES
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\0')
}

pub fn safe_name(name: &str) -> String {
    let replaced: String = name
        .replace(['/', ':'], "_")
        .replace('\0', "")
        .chars()
        .map(|c| if is_newline(c) { ' ' } else { c })
        .collect();
    let trimmed = replaced
        .trim_matches(|c: char| c == ' ' || c == '\t' || (c.is_whitespace() && !is_newline(c)));
    let base = trimmed.trim_start_matches('.');
    let base = if base.is_empty() { "download" } else { base };
    fit_bytes(base, MAX_NAME_BYTES)
}

fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => (&name[..at], &name[at + 1..]),
        _ => (name, ""),
    }
}

pub fn numbered(name: &str, n: u32) -> String {
    let (stem, ext) = split_extension(name);
    let mut tail = if ext.is_empty() {
        format!(" ({n})")
    } else {
        format!(" ({n}).{ext}")
    };
    if tail.len() >= MAX_NAME_BYTES {
        tail = format!(" ({n})");
    }
    let stem = if stem.len() + tail.len() > MAX_NAME_BYTES {
        fit_bytes(stem, MAX_NAME_BYTES - tail.len())
    } else {
        stem.to_owned()
    };
    format!("{stem}{tail}")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    pub ok: bool,
    pub path: String,
    pub bytes: u64,
    pub reason: Option<String>,
    pub recovery_path: Option<String>,
    pub source_left: bool,
}

impl Placed {
    fn failure(reason: &str) -> Self {
        Self {
            reason: Some(reason.into()),
            ..Self::default()
        }
    }
}

#[cfg(unix)]
#[path = "paths/unix.rs"]
mod unix;

#[cfg(unix)]
pub use unix::*;

#[cfg(not(unix))]
#[path = "paths/windows.rs"]
mod unsupported;

#[cfg(not(unix))]
pub use unsupported::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_problems_read_like_the_old_app() {
        assert_eq!(
            path_problem("relative.txt").as_deref(),
            Some("relative.txt isn't an absolute path")
        );
        assert_eq!(
            path_problem("/a/../b").as_deref(),
            Some("a path can't step through . or ..")
        );
        assert_eq!(
            path_problem("/a\nb").as_deref(),
            Some("a path can't hold a NUL or a line break")
        );
        assert_eq!(
            path_problem(&format!("/{}", "x".repeat(1100))).as_deref(),
            Some("a path is at most 1024 bytes")
        );
        assert_eq!(
            path_problem(""),
            Some("a path is a non-empty string".into())
        );
        assert_eq!(path_problem("/Users/me/file.txt"), None);
        assert_eq!(
            path_problem(&"y".repeat(200)),
            Some(format!("{} isn't an absolute path", "y".repeat(80)))
        );
    }

    #[test]
    fn safe_names_drop_separators_leading_dots_and_line_breaks() {
        assert_eq!(safe_name("../a/b:c"), "_a_b_c");
        assert_eq!(safe_name("  .hidden\nname "), "hidden name");
        assert_eq!(safe_name(""), "download");
        assert_eq!(numbered("a.tar", 2), "a (2).tar");
        assert_eq!(numbered("noext", 1), "noext (1)");
        assert!(safe_name(&"é".repeat(300)).len() <= MAX_NAME_BYTES);
    }

    #[cfg(unix)]
    mod unix_tests {
        use super::super::unix::missing;
        use super::*;

        fn text(path: &std::path::Path) -> String {
            path.to_string_lossy().into_owned()
        }

        #[test]
        fn a_chosen_upload_is_a_real_readable_regular_file() {
            let dir = tempfile::tempdir().expect("dir");
            let root = resolved(&text(dir.path())).expect("root");
            let file = join(&root, "report.pdf");
            std::fs::write(&file, "pdf").expect("write");
            assert_eq!(chosen_path(&file), Ok(file.clone()));
            assert_eq!(chosen_path(&root), Err("folderUpload"));
            assert_eq!(chosen_path(&join(&root, "gone.txt")), Err("missing"));
            let link = join(&root, "link.pdf");
            std::os::unix::fs::symlink(&file, &link).expect("link");
            assert_eq!(chosen_path(&link), Err("symlink"));
            assert_eq!(chosen_path("relative"), Err("notAbsolute"));
            assert_eq!(chosen_path("/a/./b"), Err("traversal"));
        }

        #[test]
        fn a_download_target_is_a_new_file_in_a_real_folder_or_a_folder() {
            let dir = tempfile::tempdir().expect("dir");
            let root = resolved(&text(dir.path())).expect("root");
            assert_eq!(download_target(&root), Ok((root.clone(), true)));
            let fresh = join(&root, "invoice.zip");
            assert_eq!(download_target(&fresh), Ok((fresh.clone(), false)));
            std::fs::write(&fresh, "x").expect("write");
            assert_eq!(download_target(&fresh), Err("exists"));
            assert_eq!(
                download_target(&join(&root, "nope/inner.zip")),
                Err("folderMissing")
            );
            assert_eq!(
                download_target(&join(&fresh, "inner.zip")),
                Err("notAFolder")
            );
        }

        #[test]
        fn staging_copies_uploads_and_placing_moves_downloads_without_replacing() {
            let dir = tempfile::tempdir().expect("dir");
            let root = resolved(&text(dir.path())).expect("root");
            let source = join(&root, "a.txt");
            std::fs::write(&source, "hello").expect("write");
            assert!(private_folder(&join(&root, "stage")));
            let copy = stage_upload(&source, &join(&root, "stage/0")).expect("staged");
            assert_eq!(std::fs::read_to_string(&copy).expect("copy"), "hello");
            let target = join(&root, "b.txt");
            let placed = place_file(&source, &target);
            assert!(placed.ok, "{placed:?}");
            assert_eq!(placed.bytes, 5);
            assert!(missing(&source));
            std::fs::write(&source, "again").expect("write");
            let refused = place_file(&source, &target);
            assert_eq!(refused.reason.as_deref(), Some("exists"));
            assert_eq!(
                free_path_in(&root, "b.txt").expect("free"),
                join(&root, "b (1).txt")
            );
            let (staging, name) = plan_staging(&root, "f-1", "x/y.zip", None).expect("plan");
            assert!(staging.starts_with(&join(&root, ".ardia-arm-f-1-")));
            assert_eq!(name, "x_y.zip");
        }
    }
}
