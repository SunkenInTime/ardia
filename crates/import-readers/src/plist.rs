pub use state::plist::{COCOA_EPOCH_SECONDS, Plist, parse_binary};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    #[test]
    fn safari_bookmarks_parse_with_unicode_titles_and_dates() {
        let bytes = std::fs::read(fixture("home/Library/Safari/Bookmarks.plist")).unwrap();
        let top = parse_binary(&bytes).unwrap();
        let bar = &top.get("Children").unwrap().as_array()[0];
        assert_eq!(
            bar.get("WebBookmarkIdentifier").and_then(Plist::as_str),
            Some("BookmarksBar")
        );
        let travel = &bar.get("Children").unwrap().as_array()[1];
        let kyoto = &travel.get("Children").unwrap().as_array()[0];
        assert_eq!(
            kyoto
                .get("URIDictionary")
                .and_then(|d| d.get("title"))
                .and_then(Plist::as_str),
            Some("京都 guide")
        );
        assert!(parse_binary(b"not a plist").is_none());
        assert!(parse_binary(&bytes[..40]).is_none());
    }

    #[test]
    fn dates_convert_from_the_cocoa_epoch() {
        assert_eq!(Plist::Date(0.0).unix_ms(), Some(978_307_200_000.0));
    }
}
