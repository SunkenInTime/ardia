pub const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
pub const MAX_NAME_CHARS: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileType {
    Pdf,
    Png,
    Jpeg,
    Gif,
    Webp,
    Text,
    Mp3,
    M4a,
    Wav,
    Ogg,
    Flac,
    Mp4,
    Webm,
}

impl FileType {
    pub const ALL: [FileType; 13] = [
        FileType::Pdf,
        FileType::Png,
        FileType::Jpeg,
        FileType::Gif,
        FileType::Webp,
        FileType::Text,
        FileType::Mp3,
        FileType::M4a,
        FileType::Wav,
        FileType::Ogg,
        FileType::Flac,
        FileType::Mp4,
        FileType::Webm,
    ];

    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            FileType::Pdf => "pdf",
            FileType::Png => "png",
            FileType::Jpeg => "jpg",
            FileType::Gif => "gif",
            FileType::Webp => "webp",
            FileType::Text => "txt",
            FileType::Mp3 => "mp3",
            FileType::M4a => "m4a",
            FileType::Wav => "wav",
            FileType::Ogg => "ogg",
            FileType::Flac => "flac",
            FileType::Mp4 => "mp4",
            FileType::Webm => "webm",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<FileType> {
        FileType::ALL
            .into_iter()
            .find(|kind| kind.extension() == key)
    }

    #[must_use]
    pub fn of_name(name: &str) -> Option<FileType> {
        let (stem, extension) = name.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        match extension.to_ascii_lowercase().as_str() {
            "jpeg" => Some(FileType::Jpeg),
            "text" | "md" | "markdown" => Some(FileType::Text),
            "oga" | "opus" => Some(FileType::Ogg),
            other => FileType::from_key(other),
        }
    }

    #[must_use]
    pub fn matches(self, bytes: &[u8]) -> bool {
        let at = |start: usize, magic: &[u8]| {
            bytes
                .get(start..)
                .is_some_and(|rest| rest.starts_with(magic))
        };
        match self {
            FileType::Pdf => at(0, b"%PDF-"),
            FileType::Png => at(0, b"\x89PNG\r\n\x1a\n"),
            FileType::Jpeg => at(0, b"\xff\xd8\xff"),
            FileType::Gif => at(0, b"GIF87a") || at(0, b"GIF89a"),
            FileType::Webp => at(0, b"RIFF") && at(8, b"WEBP"),
            FileType::Text => plain_text(bytes),
            FileType::Mp3 => {
                at(0, b"ID3") || matches!(bytes, [0xff, second, ..] if second & 0xe0 == 0xe0)
            }
            FileType::M4a | FileType::Mp4 => media_container(bytes),
            FileType::Wav => at(0, b"RIFF") && at(8, b"WAVE"),
            FileType::Ogg => at(0, b"OggS"),
            FileType::Flac => at(0, b"fLaC"),
            FileType::Webm => at(0, b"\x1a\x45\xdf\xa3"),
        }
    }
}

const LONGEST_TYPE_BOX: u32 = 1024;

fn media_container(bytes: &[u8]) -> bool {
    let Some((&[a, b, c, d, b'f', b't', b'y', b'p'], rest)) = bytes.split_first_chunk() else {
        return false;
    };
    let brand = match u32::from_be_bytes([a, b, c, d]) {
        1 => rest.get(8..12),
        size if (16..=LONGEST_TYPE_BOX).contains(&size) && size.is_multiple_of(4) => rest.get(..4),
        _ => None,
    };
    match brand {
        Some([b'i', b's', b'o', last]) => last.is_ascii_alphanumeric(),
        Some([b'm', b'p', b'4', last] | [b'3', b'g', b'p', last]) => last.is_ascii_digit(),
        Some(
            b"M4A " | b"M4B " | b"M4V " | b"M4VH" | b"M4VP" | b"avc1" | b"dash" | b"MSNV" | b"mmp4",
        ) => true,
        _ => false,
    }
}

fn starts_as_page_or_script(bytes: &[u8]) -> bool {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match bytes.trim_ascii_start() {
        [b'<', next, ..] => next.is_ascii_alphabetic() || matches!(next, b'!' | b'?' | b'/'),
        [b'#', b'!', ..] => true,
        _ => false,
    }
}

fn plain_text(bytes: &[u8]) -> bool {
    !starts_as_page_or_script(bytes)
        && std::str::from_utf8(bytes).is_ok_and(|text| {
            text.chars()
                .all(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r' | '\u{c}'))
        })
}

fn hidden_character(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
        )
}

const RESERVED_IN_NAMES: [char; 7] = [':', '*', '?', '"', '<', '>', '|'];

#[must_use]
pub fn clean_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let visible: String = last
        .chars()
        .filter(|c| !hidden_character(*c))
        .map(|c| {
            if RESERVED_IN_NAMES.contains(&c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let name = visible
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end();
    let name = match name.rsplit_once('.') {
        Some((stem, extension)) if extension.chars().count() < 10 => {
            let room = MAX_NAME_CHARS - 1 - extension.chars().count();
            let stem: String = stem.chars().take(room).collect();
            format!("{stem}.{extension}")
        }
        _ => name.chars().take(MAX_NAME_CHARS).collect(),
    };
    let name = name.trim_end();
    if name.is_empty() {
        "File".to_owned()
    } else {
        name.to_owned()
    }
}

const PRIVATE_ELSEWHERE: [&str; 14] = [
    "Library",
    "AppData",
    "Users",
    "home",
    "root",
    "etc",
    "var",
    "usr",
    "private",
    "System",
    "Windows",
    "ProgramData",
    "Program Files",
    "Program Files (x86)",
];

#[must_use]
pub fn shareable_place(file: &[&str], home: &[&str]) -> bool {
    let Some((name, folders)) = file.split_last() else {
        return false;
    };
    if home.is_empty() || name.is_empty() {
        return false;
    }
    let under = |place: &[&str]| {
        if drive_of(place).is_none() {
            return folders.starts_with(place);
        }
        folders.len() >= place.len()
            && folders
                .iter()
                .zip(place)
                .all(|(folder, part)| folder.eq_ignore_ascii_case(part))
    };
    let open = |parts: &[&str]| !parts.iter().any(|p| p.starts_with(['.', '$']));
    if under(home) {
        let rest = file.get(home.len()..).unwrap_or_default();
        return open(rest)
            && match rest {
                [first, second, _, ..] if first.eq_ignore_ascii_case("Library") => {
                    ["Mobile Documents", "CloudStorage"]
                        .iter()
                        .any(|cloud| second.eq_ignore_ascii_case(cloud))
                }
                [first, _, ..] => !["Library", "AppData"]
                    .iter()
                    .any(|private| first.eq_ignore_ascii_case(private)),
                _ => true,
            };
    }
    open(file)
        && !file.iter().any(|part| {
            PRIVATE_ELSEWHERE
                .iter()
                .any(|private| part.eq_ignore_ascii_case(private))
        })
        && match (drive_of(file), drive_of(home)) {
            (Some(theirs), Some(ours)) => !theirs.eq_ignore_ascii_case(ours),
            (None, None) => {
                let mounts: [&[&str]; 4] = [&["Volumes"], &["media"], &["mnt"], &["run", "media"]];
                mounts
                    .iter()
                    .any(|mount| under(mount) && folders.len() > mount.len())
            }
            _ => false,
        }
}

fn drive_of<'a>(path: &[&'a str]) -> Option<&'a str> {
    path.first()
        .copied()
        .filter(|first| matches!(first.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic()))
}

#[must_use]
pub fn is_blob_id(text: &str) -> bool {
    text.len() == 26 && text.bytes().all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRecord {
    pub name: String,
    pub kind: FileType,
    pub size: u64,
    pub sha256: String,
    pub blob: String,
}

impl FileRecord {
    #[must_use]
    pub fn checked(
        name: &str,
        kind: &str,
        size: u64,
        sha256: &str,
        blob: &str,
    ) -> Option<FileRecord> {
        let hash = sha256.len() == 64
            && sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if clean_name(name) != name || size > MAX_FILE_BYTES || !hash || !is_blob_id(blob) {
            return None;
        }
        let kind = FileType::from_key(kind)?;
        if FileType::of_name(name) != Some(kind) {
            return None;
        }
        Some(FileRecord {
            name: name.to_owned(),
            kind,
            size,
            sha256: sha256.to_owned(),
            blob: blob.to_owned(),
        })
    }

    #[must_use]
    pub fn describes(&self, bytes: &[u8], sha256: &str) -> bool {
        u64::try_from(bytes.len()) == Ok(self.size)
            && self.sha256 == sha256
            && self.kind.matches(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_carry_a_path_or_a_hidden_character() {
        let parts = [
            "a", "é", "/", "\\", "..", ".", " ", ":", "\u{202e}", "\0", "\n", "x.pdf",
        ];
        for a in parts {
            for b in parts {
                for c in parts {
                    for d in parts {
                        let name = clean_name(&format!("{a}{b}{c}{d}"));
                        assert!(!name.is_empty() && !name.starts_with('.'), "{name:?}");
                        assert!(!name.contains(['/', '\\']) && !name.chars().any(hidden_character));
                        assert_eq!(clean_name(&name), name);
                    }
                }
            }
        }
        assert_eq!(clean_name("/Users/ann/Taxes 2026.pdf"), "Taxes 2026.pdf");
        assert_eq!(clean_name(r"C:\Users\ann\Notes.txt"), "Notes.txt");
        assert_eq!(clean_name("/"), "File");
        let long = clean_name(&"é ".repeat(200));
        let kept = clean_name(&format!("{}.jpeg", "x".repeat(300)));
        assert!(kept.ends_with("x.jpeg") && kept.chars().count() == MAX_NAME_CHARS);
        assert!(long.chars().count() <= MAX_NAME_CHARS && clean_name(&long) == long);
    }

    #[test]
    fn only_listed_types_whose_bytes_agree_are_taken() {
        for name in [
            "a.html",
            "a.svg",
            "a.js",
            "a.exe",
            "a.command",
            "a.pdf.html",
            "pdf",
            ".pdf",
            "a.",
        ] {
            assert_eq!(FileType::of_name(name), None, "{name}");
        }
        for kind in FileType::ALL {
            assert_eq!(FileType::from_key(kind.extension()), Some(kind));
            assert!(!kind.matches(b"MZ\x90\0\x03\0\0\0\x04\0\0\0"));
        }
        assert_eq!(FileType::of_name("README.MD"), Some(FileType::Text));
        assert!(FileType::Text.matches("héllo\r\n\tworld".as_bytes()));
        assert!(!FileType::Text.matches(b"a\0b") && !FileType::Text.matches(b"\xff\xfe"));
        assert!(!FileType::Pdf.matches(b"<html>%PDF-") && FileType::Pdf.matches(b"%PDF-1.7"));
    }

    fn walk(depth: usize, path: &mut Vec<&'static str>, check: &mut impl FnMut(&[&'static str])) {
        const PARTS: [&str; 15] = [
            "Users",
            "ann",
            "bob",
            "Library",
            "Mobile Documents",
            "Keychains",
            "AppData",
            ".ssh",
            "etc",
            "Volumes",
            "C:",
            "D:",
            "$RECYCLE.BIN",
            "Docs",
            "a.pdf",
        ];
        check(path);
        if depth == 0 {
            return;
        }
        for part in PARTS {
            path.push(part);
            walk(depth - 1, path, check);
            path.pop();
        }
    }

    #[test]
    fn every_short_path_is_shareable_only_from_a_persons_own_places() {
        for home in [vec!["Users", "ann"], vec!["C:", "Users", "ann"]] {
            let mut allowed = 0;
            walk(5, &mut Vec::new(), &mut |path| {
                if !shareable_place(path, &home) {
                    return;
                }
                allowed += 1;
                assert!(!path.iter().any(|p| p.starts_with('.')), "{path:?}");
                let owned = match path.strip_prefix(home.as_slice()) {
                    Some([_]) => true,
                    Some([first, second, ..]) => match *first {
                        "Library" => *second == "Mobile Documents",
                        first => first != "AppData",
                    },
                    _ => match path {
                        ["D:", rest @ ..] => {
                            home.first() == Some(&"C:")
                                && !["$RECYCLE.BIN", "Users", "Library", "AppData", "etc"]
                                    .iter()
                                    .any(|private| rest.contains(private))
                        }
                        ["Volumes", rest @ ..] => {
                            home.first() == Some(&"Users")
                                && rest.len() > 1
                                && !rest.contains(&"Users")
                                && !rest.contains(&"Library")
                        }
                        _ => false,
                    },
                };
                assert!(owned, "{path:?}");
            });
            assert!(allowed > 0);
        }
        assert!(!shareable_place(&["Users", "ann", "a.pdf"], &[]));
        assert!(!shareable_place(
            &["home", "Ann", "a.pdf"],
            &["home", "ann"]
        ));
        assert!(shareable_place(
            &["run", "media", "ann", "a.pdf"],
            &["home", "ann"]
        ));
    }

    #[test]
    fn a_media_file_needs_a_real_type_box() {
        let file = |size: u32, brand: &[u8]| {
            let mut bytes = size.to_be_bytes().to_vec();
            bytes.extend(b"ftyp");
            bytes.extend(brand);
            bytes
        };
        for kind in [FileType::Mp4, FileType::M4a] {
            for brand in [
                b"isom", b"iso6", b"mp42", b"M4A ", b"M4V ", b"3gp5", b"dash",
            ] {
                assert!(kind.matches(&file(24, brand)), "{brand:?}");
            }
            assert!(kind.matches(&file(1, b"\0\0\0\0\0\0\0\x20isom")));
            assert!(!kind.matches(b"<b> ftyp</b>") && !kind.matches(b"<b> ftypisom"));
            for size in [0, 2, 15, 18, LONGEST_TYPE_BOX + 4, u32::MAX] {
                assert!(!kind.matches(&file(size, b"isom")), "{size}");
            }
            for brand in [&b"heic"[..], b"avif", b"</b>", b"iso", b""] {
                assert!(!kind.matches(&file(24, brand)), "{brand:?}");
            }
        }
    }

    #[test]
    fn text_that_starts_as_a_page_or_a_script_is_refused() {
        for text in [
            "<script>alert(1)</script>",
            "<!DOCTYPE html><p>",
            "<?xml version='1.0'?><svg/>",
            "  \n\t<html>",
            "\u{feff}<b>",
            "\u{feff} </p>",
            "#!/bin/sh\nrm",
        ] {
            assert!(!FileType::Text.matches(text.as_bytes()), "{text}");
        }
        for text in [
            "# Notes",
            "<3 this",
            "a < b",
            "Use <script> with care",
            "",
            "#",
        ] {
            assert!(FileType::Text.matches(text.as_bytes()), "{text}");
        }
    }

    #[test]
    fn a_name_windows_reads_as_a_path_is_not_a_name() {
        let hash = "0".repeat(64);
        let id = "abcdefghijklmnopqrstuvwx27";
        for raw in [
            "C:report.pdf",
            "report.pdf:hidden.pdf",
            "a|b.pdf",
            "a?.pdf",
            "<b>.pdf",
        ] {
            let name = clean_name(raw);
            assert!(!name.contains(RESERVED_IN_NAMES), "{name}");
            assert_eq!(FileRecord::checked(raw, "pdf", 8, &hash, id), None, "{raw}");
            assert!(
                FileRecord::checked(&name, "pdf", 8, &hash, id).is_some(),
                "{name}"
            );
        }
        assert_eq!(clean_name("C:report.pdf"), "C-report.pdf");
        assert_eq!(clean_name("report.pdf"), "report.pdf");
    }

    #[test]
    fn a_windows_home_matches_in_any_case_and_others_only_exactly() {
        let file = ["c:", "users", "A", "Documents", "x.pdf"];
        assert!(shareable_place(&file, &["C:", "Users", "a"]));
        assert!(!shareable_place(
            &["c:", "users", "b", "x.pdf"],
            &["C:", "Users", "a"]
        ));
        let private = ["c:", "users", "a", "appdata", "x.pdf"];
        assert!(!shareable_place(&private, &["C:", "Users", "a"]));
        assert!(!shareable_place(&["Home", "a", "x.pdf"], &["home", "a"]));
    }

    #[test]
    fn a_record_is_taken_only_when_every_field_is_in_bounds() {
        let hash = "0123456789abcdef".repeat(4);
        let of = |name: &str, kind: &str, size: u64, hash: &str, blob: &str| {
            FileRecord::checked(name, kind, size, hash, blob)
        };
        let id = "abcdefghijklmnopqrstuvwx27";
        let good = of("a.pdf", "pdf", 8, &hash, id);
        let describes = |bytes: &[u8], sha256: &str| {
            good.as_ref()
                .is_some_and(|record| record.describes(bytes, sha256))
        };
        assert!(describes(b"%PDF-1.7", &hash));
        assert!(!describes(b"%PDF-1.70", &hash), "another length");
        assert!(!describes(b"%PDF-1.7", &"0".repeat(64)), "another hash");
        assert!(!describes(b"<script>", &hash), "another type");
        for bad in [
            of("../a.pdf", "pdf", 8, &hash, id),
            of("/Users/ann/a.pdf", "pdf", 8, &hash, id),
            of("", "pdf", 8, &hash, id),
            of("a.html", "html", 8, &hash, id),
            of("a.html", "pdf", 8, &hash, id),
            of("a.png", "pdf", 8, &hash, id),
            of("a", "pdf", 8, &hash, id),
            of("a.pdf", "pdf", MAX_FILE_BYTES + 1, &hash, id),
            of("a.pdf", "pdf", 8, &hash.to_uppercase(), id),
            of("a.pdf", "pdf", 8, "", id),
            of("a.pdf", "pdf", 8, &hash, ""),
            of("a.pdf", "pdf", 8, &hash, "../../../../../etc/passwd1"),
        ] {
            assert_eq!(bad, None);
        }
    }
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(14)]
fn pages_scripts_and_programs_never_pass_as_a_viewer_type() {
    let bytes: [u8; 12] = kani::any();
    let kind = FileType::ALL[kani::any_where(|i: &usize| *i < FileType::ALL.len())];
    if kind == FileType::Text {
        kani::assume(starts_as_page_or_script(&bytes));
    } else {
        kani::assume(
            bytes[0] == b'<'
                || bytes.starts_with(b"#!")
                || bytes.starts_with(b"MZ")
                || bytes.starts_with(b"\x7fELF"),
        );
    }
    assert!(!kind.matches(&bytes));
}
