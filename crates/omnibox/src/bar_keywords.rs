pub const BAR_KEYWORDS: &[(&str, &[&str])] = &[
    ("newTab", &["open tab"]),
    (
        "capture",
        &["screenshot", "capture area", "screen grab", "snip"],
    ),
    (
        "captureVisiblePage",
        &[
            "screenshot",
            "copy screenshot",
            "screenshot visible page",
            "screen grab",
        ],
    ),
    (
        "captureFullPage",
        &[
            "full page screenshot",
            "long screenshot",
            "screenshot whole page",
        ],
    ),
    ("newIncognitoWindow", &["private window", "incognito"]),
    (
        "closeAllTabs",
        &["clear unpinned tabs", "close unpinned tabs", "clear today"],
    ),
    (
        "closeDuplicateTabs",
        &[
            "close duplicate tabs",
            "dedupe",
            "deduplicate tabs",
            "duplicates",
            "remove duplicate tabs",
        ],
    ),
    ("reopenClosedTab", &["undo close", "restore tab"]),
    (
        "togglePin",
        &[
            "pin",
            "unpin",
            "pin tab",
            "unpin tab",
            "remove from top apps",
            "favorites",
        ],
    ),
    (
        "togglePin:row",
        &[
            "pin",
            "pinned tabs",
            "pin as row",
            "move to pinned",
            "favorites",
        ],
    ),
    ("cleanUpTabs", &["tidy tabs"]),
    (
        "tidyPins",
        &[
            "tidy pinned tabs",
            "organize pins",
            "pinned folders",
            "remove duplicate pins",
        ],
    ),
    (
        "sortTabs:site",
        &["sort by site", "sort by domain", "order tabs"],
    ),
    (
        "sortTabs:title",
        &[
            "sort by title",
            "sort by name",
            "alphabetize tabs",
            "order tabs",
        ],
    ),
    ("newGroupWithTabs", &["tab group"]),
    ("reload", &["refresh"]),
    ("forceReload", &["hard reload", "hard refresh"]),
    ("toggleMute", &["mute", "unmute", "silence", "mute tab"]),
    (
        "toggleMute:site",
        &["mute site", "unmute site", "silence site"],
    ),
    ("copyUrl", &["copy link"]),
    ("copyUrlAsMarkdown", &["markdown link"]),
    ("bookmarkPage", &["add bookmark", "bookmark"]),
    ("share", &["airdrop", "share link", "send link"]),
    ("zoomReset", &["reset zoom"]),
    ("devTools", &["inspect", "devtools", "console"]),
    ("inspectElements", &["inspect element", "element picker"]),
    ("javaScriptConsole", &["js console"]),
    ("viewSource", &["page source"]),
    ("savePage", &["save as"]),
    ("installPageAsApp", &["install app", "install page"]),
    ("openInApp", &["open in app", "open app"]),
    ("cast", &["cast tab"]),
    (
        "toggleTabLayout",
        &[
            "tab layout",
            "top tabs",
            "tabs on top",
            "tabs across the top",
            "horizontal tabs",
            "horizontal row",
            "tab bar",
            "tab strip",
            "vertical tabs",
            "vertical sidebar",
            "sidebar tabs",
            "tabs in sidebar",
        ],
    ),
    (
        "toggleSidebar",
        &[
            "toggle sidebar",
            "hide sidebar",
            "show sidebar",
            "focus mode",
        ],
    ),
    ("toggleBookmarksBar", &["bookmarks bar"]),
    ("downloads", &["show downloads", "dl"]),
    ("taskManager", &["open task manager"]),
    ("addExtension", &["install extension"]),
    ("newLittleArdia", &["little arc", "mini window"]),
    ("showHistory", &["show history"]),
    ("manageBookmarks", &["manage bookmarks", "show bookmarks"]),
    ("openSettings", &["preferences", "prefs", "options"]),
    (
        "clearBrowsingData",
        &["clear history", "clear cache", "clear cookies"],
    ),
    (
        "importBrowserData",
        &["import bookmarks", "import passwords"],
    ),
    (
        "exportBookmarks",
        &["export bookmarks", "backup bookmarks", "bookmarks html"],
    ),
    ("keyboardShortcuts", &["shortcuts", "hotkeys"]),
    ("newProfile", &["create profile"]),
    ("setAppearance:dark", &["dark mode"]),
    ("setAppearance:light", &["light mode"]),
    (
        "setAppearance:auto",
        &["auto appearance", "system appearance"],
    ),
];

pub struct FilterWords<'a> {
    words: Vec<&'a str>,
    seen: std::collections::HashSet<&'a str>,
    remaining: std::str::SplitWhitespace<'a>,
}

impl<'a> FilterWords<'a> {
    pub fn new(query: &'a str) -> Self {
        Self {
            words: Vec::new(),
            seen: std::collections::HashSet::new(),
            remaining: query.split_whitespace(),
        }
    }

    pub fn all(&mut self, mut matches: impl FnMut(&'a str) -> bool) -> bool {
        if !self.words.iter().all(|&word| matches(word)) {
            return false;
        }
        for word in &mut self.remaining {
            if self.seen.insert(word) {
                self.words.push(word);
                if !matches(word) {
                    return false;
                }
            }
        }
        true
    }
}

pub fn command_bar_keywords(id: &str) -> &'static [&'static str] {
    BAR_KEYWORDS
        .iter()
        .find(|(action, _)| *action == id)
        .map_or(&[], |(_, words)| words)
}

pub fn keyword_strings(id: &str) -> Vec<String> {
    command_bar_keywords(id)
        .iter()
        .map(|word| (*word).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_filter_words_reach_each_row_only_once_in_first_seen_order() {
        let query = "view\t例\u{2003}view sidebar\n".repeat(25_000);
        let mut words = FilterWords::new(&query);
        assert!(!words.all(|word| word != "例"));
        assert_eq!(words.seen.len(), 2);
        for _ in 0..2 {
            let mut checked = Vec::new();
            assert!(words.all(|word| {
                checked.push(word);
                true
            }));
            assert_eq!(checked.len(), 3);
            assert_eq!(checked, ["view", "例", "sidebar"]);
        }
    }

    #[test]
    fn every_row_can_stop_on_a_different_word() {
        for query in ["", "x", "x x", "x y x z y", "z x y y z"] {
            for rows in 0..512 {
                let mut words = FilterWords::new(query);
                for shift in [0, 3, 6] {
                    let mask = (rows >> shift) & 7;
                    let accepts = |word: &str| match word {
                        "x" => mask & 1 != 0,
                        "y" => mask & 2 != 0,
                        _ => mask & 4 != 0,
                    };
                    assert_eq!(words.all(accepts), query.split_whitespace().all(accepts));
                }
            }
        }
    }

    #[test]
    fn keywords_are_listed_per_action_with_an_argument_kept_apart() {
        assert_eq!(command_bar_keywords("setAppearance:dark"), &["dark mode"]);
        assert!(command_bar_keywords("setAppearance").is_empty());
        assert!(command_bar_keywords("togglePin").contains(&"pin tab"));
        assert!(command_bar_keywords("togglePin:row").contains(&"pinned tabs"));
        assert!(command_bar_keywords("no-such-command").is_empty());
    }

    #[test]
    fn every_action_is_listed_once() {
        let mut seen = std::collections::HashSet::new();
        for (action, words) in BAR_KEYWORDS {
            assert!(seen.insert(*action), "{action} listed twice");
            assert!(!words.is_empty(), "{action} has no keywords");
        }
    }
}
