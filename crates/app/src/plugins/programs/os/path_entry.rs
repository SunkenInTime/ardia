pub fn change(
    path: &str,
    bin: &str,
    owned: bool,
    linked: bool,
    expandable: bool,
) -> Option<String> {
    let mut entries: Vec<_> = path.split(';').collect();
    if !linked {
        if !owned {
            return None;
        }
        let index = entries.iter().rposition(|entry| *entry == bin)?;
        entries.remove(index);
        return Some(entries.join(";"));
    }
    let normalize = |entry: &str| {
        entry
            .trim()
            .trim_matches('"')
            .trim_end_matches(['/', '\\'])
            .replace('/', "\\")
            .to_lowercase()
    };
    let target = normalize(bin);
    if entries.iter().any(|entry| {
        let key = normalize(entry);
        key == target || (expandable && key == r"%localappdata%\ardia\bin")
    }) {
        return None;
    }
    Some(if path.is_empty() {
        bin.to_owned()
    } else {
        format!("{path};{bin}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIN: &str = r"C:\Users\Zoë\AppData\Local\Ardia\bin";

    #[test]
    fn relinking_and_withdrawing_only_reverse_our_own_append() {
        for original in [
            "",
            r"%USERPROFILE%\bin",
            r"A;;B;",
            r#""C:\My tools";C:\other"#,
        ] {
            let append = change(original, BIN, false, true, true).unwrap();
            assert_eq!(append.split(';').next_back(), Some(BIN));
            for mask in 0..256 {
                let mut path = original.to_owned();
                let mut owned = false;
                for bit in 0..8 {
                    let linked = mask & (1 << bit) != 0;
                    if let Some(next) = change(&path, BIN, owned, linked, true) {
                        path = next;
                        owned = linked;
                    }
                    assert_eq!(path, if linked { &append } else { original });
                    assert_eq!(owned, linked);
                }
            }
            assert_eq!(
                change(&format!("{append};later"), BIN, true, false, true).unwrap(),
                if original.is_empty() {
                    "later".into()
                } else {
                    format!("{original};later")
                }
            );
        }
    }

    #[test]
    fn leave_manual_entries_and_unrelated_edits_alone() {
        for manual in [
            BIN,
            r#""c:/users/zoë/appdata/local/ardia/bin/""#,
            r"%LOCALAPPDATA%\Ardia\bin",
        ] {
            for linked in [false, true] {
                assert_eq!(change(manual, BIN, false, linked, true), None);
            }
        }
        assert!(change(r"%LOCALAPPDATA%\Ardia\bin", BIN, false, true, false).is_some());
        assert_eq!(change("another", BIN, true, false, true), None);
        assert_eq!(
            change(&format!("{BIN};{BIN}"), BIN, true, false, true),
            Some(BIN.to_owned())
        );
    }
}
