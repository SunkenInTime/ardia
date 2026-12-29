use std::fs::DirEntry;
use std::io;

pub fn sorted_names(
    entries: impl IntoIterator<Item = io::Result<DirEntry>>,
) -> io::Result<Vec<String>> {
    let mut names = entries
        .into_iter()
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_that_breaks_off_is_an_error_and_never_a_short_list() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b", "a"] {
            std::fs::write(dir.path().join(name), name).unwrap();
        }
        let whole = || std::fs::read_dir(dir.path()).unwrap();
        assert_eq!(sorted_names(whole()).unwrap(), ["a", "b"]);
        let cut_short = whole()
            .take(1)
            .chain([Err(io::Error::other("read failed"))]);
        assert!(sorted_names(cut_short).is_err());
    }
}
