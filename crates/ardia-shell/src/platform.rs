pub(crate) fn file_address_path(decoded: &str) -> &str {
    path_on(decoded, cfg!(windows))
}

fn path_on(decoded: &str, has_drives: bool) -> &str {
    decoded
        .strip_prefix('/')
        .filter(|rest| has_drives && is_windows_drive(rest))
        .unwrap_or(decoded)
}

pub(crate) fn is_windows_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_windows_drops_the_slash_before_a_drive_letter() {
        assert_eq!(path_on("/C:/tmp/a.png", true), "C:/tmp/a.png");
        assert_eq!(path_on("/C:/tmp/a.png", false), "/C:/tmp/a.png");
        for has_drives in [true, false] {
            for kept in ["/tmp/a.png", "C:/tmp/a.png", "//C:/a.png", "/C:", "/", ""] {
                assert_eq!(path_on(kept, has_drives), kept);
            }
        }
    }
}
