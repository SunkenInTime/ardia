use super::wire_profile_name;

pub(super) fn windows_profile_directory(wire_name: &str) -> String {
    if wire_name.is_empty() {
        return "Default".to_owned();
    }
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut dir = String::from("Ardia ");
    for byte in wire_name.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' {
            dir.push(byte as char);
        } else {
            dir.push('_');
            dir.push(HEX[(byte >> 4) as usize] as char);
            dir.push(HEX[(byte & 0xf) as usize] as char);
        }
    }
    dir
}

pub fn profile_folder_on_disk(folder: &str, windows: bool) -> String {
    if windows {
        windows_profile_directory(wire_profile_name(folder))
    } else {
        folder.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_folder_has_the_name_its_engine_gives_it() {
        for (folder, windows) in [
            ("Default", "Default"),
            ("Profile my-profile-1", "Ardia my-profile-1"),
            ("Profile Work", "Ardia _57ork"),
        ] {
            assert_eq!(profile_folder_on_disk(folder, true), windows);
            assert_eq!(profile_folder_on_disk(folder, false), folder);
        }
    }
}
