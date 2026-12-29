#[cfg(feature = "wayland")]
use std::time::Duration;
use std::{collections::VecDeque, path::PathBuf};

use gpui::{ExternalItems, ExternalPaths, FileDropEvent, Pixels, Point};
use http_client::Url;

pub(crate) const URI_LIST: &str = "text/uri-list";
pub(crate) const MOZ_URL: &str = "text/x-moz-url";
pub(crate) const LINK_TYPES: [&str; 2] = [URI_LIST, MOZ_URL];
pub(crate) const TEXT_MIME_TYPES: [&str; 3] =
    ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
pub(crate) const DROP_TEXT_TYPES: [&str; 5] = [
    TEXT_MIME_TYPES[0],
    TEXT_MIME_TYPES[1],
    TEXT_MIME_TYPES[2],
    "TEXT",
    "STRING",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DroppedPayload {
    Paths(ExternalPaths),
    Items(ExternalItems),
}

impl DroppedPayload {
    pub(crate) fn entered_at(self, position: Point<Pixels>) -> FileDropEvent {
        match self {
            Self::Paths(paths) => FileDropEvent::Entered { position, paths },
            Self::Items(items) => FileDropEvent::ItemsEntered { position, items },
        }
    }
}

#[cfg_attr(test, derive(Clone))]
#[derive(Debug, Default)]
pub(crate) struct DropReader {
    left: VecDeque<&'static str>,
    reading: Option<&'static str>,
    paths: Vec<PathBuf>,
    urls: Vec<String>,
    text: Option<String>,
    links_left_out: bool,
}

impl DropReader {
    pub(crate) fn new(offered: &[&str]) -> Self {
        let of = |types: &'static [&'static str]| {
            let known = types.iter().copied();
            known.filter(|kind| offered.contains(kind))
        };
        Self {
            left: of(&LINK_TYPES)
                .chain(of(&DROP_TEXT_TYPES).take(1))
                .collect(),
            ..Self::default()
        }
    }

    pub(crate) fn wanted(&self) -> Option<&'static str> {
        self.reading.or_else(|| self.left.front().copied())
    }

    pub(crate) fn start_next(&mut self) -> Option<&'static str> {
        if self.reading.is_none() {
            self.reading = self.left.pop_front();
            return self.reading;
        }
        None
    }

    #[cfg(feature = "wayland")]
    pub(crate) fn time_kept_for_the_rest(&self, each: Duration) -> Duration {
        each * self.left.len() as u32
    }

    #[cfg(feature = "x11")]
    pub(crate) fn is_the_last_chance(&self) -> bool {
        self.left.is_empty() && !self.is_usable()
    }

    pub(crate) fn received(&mut self, bytes: Option<&[u8]>) {
        let Some(kind) = self.reading.take() else {
            return;
        };
        let bytes = bytes.unwrap_or_default();
        if !ExternalItems::fits(bytes.len()) {
            log::warn!("a drag's {kind} is too big to take");
            return;
        }
        self.decode(kind, bytes);
        if !self.paths.is_empty() {
            self.left.clear();
        } else if !self.urls.is_empty() {
            self.left.retain(|kind| !LINK_TYPES.contains(kind));
        }
    }

    fn decode(&mut self, kind: &str, bytes: &[u8]) {
        match kind {
            URI_LIST => self.add_links(&String::from_utf8_lossy(bytes)),
            MOZ_URL => {
                let (pairs, _) = bytes.as_chunks();
                let units: Vec<u16> = pairs.iter().copied().map(u16::from_le_bytes).collect();
                let text = String::from_utf16_lossy(&units);
                let links: Vec<&str> = text.lines().step_by(2).collect();
                self.add_links(&links.join("\n"));
            }
            _ => {
                let Ok(text) = std::str::from_utf8(bytes) else {
                    return;
                };
                let text = text.trim_end_matches('\0');
                if self.urls.is_empty() && names_only_files(text) {
                    self.add_links(text);
                } else {
                    self.text = Some(text.to_owned());
                }
            }
        }
    }

    fn add_links(&mut self, list: &str) {
        self.links_left_out = false;
        for link in list.lines() {
            let link =
                link.trim_matches(|c: char| c.is_whitespace() || c == '\0' || c == '\u{feff}');
            if link.is_empty() || link.starts_with('#') {
                continue;
            }
            match Url::parse(link) {
                Ok(url) if url.scheme() == "file" => match url.to_file_path() {
                    Ok(path) => self.paths.push(path),
                    Err(()) => {
                        self.links_left_out = true;
                        log::error!("a dropped file link names no path here");
                    }
                },
                Ok(_) => self.urls.push(link.to_owned()),
                Err(problem) => {
                    self.links_left_out = true;
                    log::warn!("a dropped link can't be read: {problem}");
                }
            }
        }
    }

    pub(crate) fn is_done(&self) -> bool {
        self.wanted().is_none()
    }

    pub(crate) fn refuses(&self) -> bool {
        self.is_done() && !self.is_usable()
    }

    pub(crate) fn is_usable(&self) -> bool {
        !self.paths.is_empty()
            || !self.urls.is_empty()
            || self.text.as_ref().is_some_and(|text| !text.is_empty())
    }

    pub(crate) fn payload(&self) -> Option<DroppedPayload> {
        if !self.paths.is_empty() {
            let paths = self.paths.iter().cloned().collect();
            return Some(DroppedPayload::Paths(ExternalPaths(paths)));
        }
        ExternalItems::from_drag(self.urls.clone(), self.text.clone(), self.links_left_out)
            .map(DroppedPayload::Items)
    }
}

fn names_only_files(text: &str) -> bool {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    lines.next().is_some_and(|line| line.starts_with("file://"))
        && lines.all(|line| line.starts_with("file://"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "text/plain;charset=utf-8";

    fn moz(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn read(data: &[(&str, &[u8])]) -> (Vec<&'static str>, DropReader) {
        let offered: Vec<&str> = data.iter().map(|(kind, _)| *kind).collect();
        let mut reader = DropReader::new(&offered);
        let mut asked = Vec::new();
        while let Some(kind) = reader.start_next() {
            assert_eq!(reader.start_next(), None, "one read at a time");
            assert_eq!(reader.wanted(), Some(kind));
            asked.push(kind);
            reader.received(data.iter().find(|(k, _)| *k == kind).map(|(_, b)| *b));
        }
        assert!(reader.is_done());
        assert_eq!(reader.refuses(), reader.payload().is_none());
        (asked, reader)
    }

    fn items(urls: &[&str], text: Option<&str>) -> Option<DroppedPayload> {
        Some(DroppedPayload::Items(ExternalItems {
            paths: Vec::new(),
            urls: urls.iter().map(|url| (*url).to_owned()).collect(),
            text: text.map(str::to_owned),
            links_left_out: false,
        }))
    }

    #[test]
    fn files_win_and_nothing_else_is_read() {
        let list = b"# from a file manager\r\nfile:///tmp/a%20b.txt\r\nhttps://a.test/\r\nfile:///tmp/c\r\n";
        let (asked, reader) = read(&[(TEXT, b"/tmp/a b.txt"), (URI_LIST, list)]);
        assert_eq!(asked, [URI_LIST]);
        let paths = [PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/c")];
        assert_eq!(
            reader.payload(),
            Some(DroppedPayload::Paths(ExternalPaths(
                paths.into_iter().collect()
            )))
        );
    }

    #[test]
    fn a_program_that_offers_a_file_only_as_text_still_drops_it() {
        for kind in DROP_TEXT_TYPES {
            let (_, reader) = read(&[(kind, b"file:///tmp/a%20b.txt\r\nfile:///tmp/c\r\n\0")]);
            let paths = [PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/c")];
            let paths = ExternalPaths(paths.into_iter().collect());
            assert_eq!(reader.payload(), Some(DroppedPayload::Paths(paths)));
        }
        for text in ["see file:///tmp/a", "file:///tmp/a\nis the file"] {
            let (_, reader) = read(&[(TEXT, text.as_bytes())]);
            assert_eq!(reader.payload(), items(&[], Some(text)));
        }
        let link: (&str, &[u8]) = (URI_LIST, b"https://a.test/");
        let (_, reader) = read(&[link, (TEXT, b"file:///tmp/a")]);
        assert_eq!(
            reader.payload(),
            items(&["https://a.test/"], Some("file:///tmp/a"))
        );
    }

    #[test]
    fn a_link_arrives_with_its_text_from_either_link_type() {
        let titled = moz("https://a.test/x?y=1\nA page\nhttps://b.test/\nAnother");
        let (asked, reader) = read(&[
            ("text/html", b"<a>"),
            (MOZ_URL, &titled),
            ("UTF8_STRING", b"A page\0"),
        ]);
        assert_eq!(asked, [MOZ_URL, "UTF8_STRING"]);
        let both = ["https://a.test/x?y=1", "https://b.test/"];
        assert_eq!(reader.payload(), items(&both, Some("A page")));

        let (asked, reader) = read(&[
            (MOZ_URL, &titled),
            (URI_LIST, b"https://a.test/\r\n"),
            (TEXT, b"https://a.test/"),
        ]);
        assert_eq!(asked, [URI_LIST, TEXT]);
        assert_eq!(
            reader.payload(),
            items(&["https://a.test/"], Some("https://a.test/"))
        );
    }

    #[test]
    fn a_list_says_when_one_of_its_links_was_left_out() {
        for (list, urls, left_out) in [
            ("https://a.test/\r\nmailto:a@a.test", 2, false),
            ("# note\r\nhttps://a.test/", 1, false),
            ("https://a.test/\r\nno link", 1, true),
            ("file://elsewhere/a\r\nhttps://a.test/", 1, true),
        ] {
            let (_, reader) = read(&[(URI_LIST, list.as_bytes()), (TEXT, b"A name")]);
            let Some(DroppedPayload::Items(items)) = reader.payload() else {
                panic!("{list}");
            };
            assert_eq!((items.urls.len(), items.links_left_out), (urls, left_out));
        }
    }

    #[test]
    fn the_second_link_type_is_read_when_the_first_gives_no_link() {
        let titled = moz("https://a.test/\nA page");
        let too_big = vec![b'a'; ExternalItems::MAX_BYTES + 1];
        for list in [b"# only a note\r\n", &b"no link\r\n"[..], b"", &too_big] {
            let (asked, reader) = read(&[(URI_LIST, list), (MOZ_URL, &titled), (TEXT, b"A page")]);
            assert_eq!(asked, [URI_LIST, MOZ_URL, TEXT]);
            assert_eq!(
                reader.payload(),
                items(&["https://a.test/"], Some("A page"))
            );
        }
        let file = moz("file:///tmp/a\na");
        let (asked, reader) = read(&[(URI_LIST, b""), (MOZ_URL, &file), (TEXT, b"a")]);
        assert_eq!(asked, [URI_LIST, MOZ_URL], "a file still ends the reading");
        assert!(matches!(reader.payload(), Some(DroppedPayload::Paths(_))));
    }

    #[test]
    fn text_is_read_in_the_best_type_offered_and_kept_as_it_is() {
        let text = "  Grüße,\nzwei Zeilen  ";
        for (offered, best) in [
            (["text/plain", "UTF8_STRING", TEXT], TEXT),
            (["text/plain", "STRING", "UTF8_STRING"], "UTF8_STRING"),
            (["STRING", "TEXT", "text/plain"], "text/plain"),
            (["STRING", "TEXT", "text/html"], "TEXT"),
        ] {
            let (asked, reader) = read(&offered.map(|kind| (kind, text.as_bytes())));
            assert_eq!(asked, [best]);
            assert_eq!(reader.payload(), items(&[], Some(text)));
        }
    }

    #[test]
    fn a_value_that_is_too_big_is_left_out_and_the_link_beside_it_stays() {
        let link: (&str, &[u8]) = (URI_LIST, b"https://a.test/");
        let fits = vec![b'a'; ExternalItems::MAX_BYTES];
        let whole = std::str::from_utf8(&fits).ok();
        let (_, reader) = read(&[link, (TEXT, &fits)]);
        assert_eq!(reader.payload(), items(&["https://a.test/"], whole));
        let too_big = vec![b'a'; ExternalItems::MAX_BYTES + 1];
        let (_, reader) = read(&[link, (TEXT, &too_big)]);
        assert_eq!(reader.payload(), items(&["https://a.test/"], None));
        assert!(read(&[(TEXT, &too_big)]).1.refuses());
    }

    #[cfg(feature = "wayland")]
    #[test]
    fn every_type_has_time_left_however_slow_the_ones_before_it_are() {
        let (whole, each) = (Duration::from_secs(4), Duration::from_millis(500));
        let types = [URI_LIST, MOZ_URL, TEXT];
        for offered in 1..1usize << types.len() {
            let offered: Vec<&str> = (0..types.len())
                .filter(|at| offered & (1 << at) != 0)
                .map(|at| types[at])
                .collect();
            for slow in 0..1usize << offered.len() {
                let mut reader = DropReader::new(&offered);
                let mut spent = Duration::ZERO;
                for at in 0..offered.len() {
                    reader.start_next().unwrap();
                    let until = whole - reader.time_kept_for_the_rest(each);
                    assert!(until - spent >= each, "{offered:?} {slow:b}");
                    assert!(at + 1 < offered.len() || until == whole);
                    if slow & (1 << at) != 0 {
                        spent = until;
                    }
                    reader.received(None);
                }
                assert!(spent <= whole && reader.is_done());
            }
        }
    }

    #[cfg(feature = "x11")]
    #[test]
    fn only_a_type_that_could_still_save_the_drag_is_its_last_chance() {
        let mut reader = DropReader::new(&[URI_LIST, TEXT]);
        reader.start_next();
        assert!(!reader.is_the_last_chance(), "the text is left");
        let mut with_link = reader.clone();
        with_link.received(Some(b"https://a.test/"));
        with_link.start_next();
        assert!(!with_link.is_the_last_chance(), "the link can be dropped");
        reader.received(None);
        reader.start_next();
        assert!(reader.is_the_last_chance());
    }

    #[test]
    fn a_drag_with_nothing_to_drop_is_refused() {
        for data in [
            &[][..],
            &[("image/png", &b"png"[..]), ("STRING", b"\xe9")],
            &[(URI_LIST, b""), (TEXT, b"")],
            &[(URI_LIST, b"# only a note\r\nno link\r\n")],
            &[(TEXT, b"\xff\xfe")],
        ] {
            let (_, reader) = read(data);
            assert!(reader.refuses(), "{data:?}");
            assert_eq!(reader.payload(), None);
        }
        let mut unread = DropReader::new(&[URI_LIST, TEXT]);
        assert!(!unread.refuses(), "nobody knows yet");
        unread.start_next();
        unread.received(None);
        assert_eq!(unread.wanted(), Some(TEXT), "the text can still come");
        unread.start_next();
        unread.received(None);
        assert!(unread.refuses());
    }

    #[test]
    fn the_entered_event_says_what_the_drag_carries() {
        let at = gpui::point(gpui::px(3.), gpui::px(4.));
        let entered = |payload: Option<DroppedPayload>| payload.unwrap().entered_at(at);
        assert!(matches!(
            entered(read(&[(URI_LIST, b"file:///tmp/a")]).1.payload()),
            FileDropEvent::Entered { position, .. } if position == at
        ));
        assert!(matches!(
            entered(read(&[(TEXT, b"text")]).1.payload()),
            FileDropEvent::ItemsEntered { position, .. } if position == at
        ));
    }
}
