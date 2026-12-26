#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Blast {
    Subprocesses,
    Filesystem,
    Network,
    BrowserTabs,
    Engine,
    Cdp,
    ChromeOverrides,
    WebViewOrigins,
    SecretsClipboard,
    PageScripts,
}

impl Blast {
    pub const ALL: [Blast; 10] = [
        Blast::Subprocesses,
        Blast::Filesystem,
        Blast::Network,
        Blast::Cdp,
        Blast::Engine,
        Blast::BrowserTabs,
        Blast::ChromeOverrides,
        Blast::PageScripts,
        Blast::WebViewOrigins,
        Blast::SecretsClipboard,
    ];

    pub const fn title(self) -> &'static str {
        match self {
            Blast::Subprocesses => "Subprocesses",
            Blast::Filesystem => "Filesystem",
            Blast::Network => "Network",
            Blast::BrowserTabs => "Browser & Tabs",
            Blast::Engine => "Engine & Browser State",
            Blast::Cdp => "CDP DevTools",
            Blast::ChromeOverrides => "Chrome & Window Overrides",
            Blast::WebViewOrigins => "WebView Origins",
            Blast::SecretsClipboard => "Secrets & Clipboard",
            Blast::PageScripts => "Extensions & Page Scripts",
        }
    }

    pub const fn symbol(self) -> &'static str {
        match self {
            Blast::Subprocesses => "terminal",
            Blast::Filesystem => "folder",
            Blast::Network => "network",
            Blast::BrowserTabs => "macwindow",
            Blast::Engine => "cpu",
            Blast::Cdp => "wrench.and.screwdriver",
            Blast::ChromeOverrides => "rectangle.3.group",
            Blast::WebViewOrigins => "globe",
            Blast::SecretsClipboard => "key",
            Blast::PageScripts => "puzzlepiece.extension",
        }
    }

    pub const fn summary(self) -> &'static str {
        match self {
            Blast::Subprocesses => "Runs programs on this computer with your account's access.",
            Blast::Filesystem => "Reads and writes files your account can reach.",
            Blast::Network => "Connects to any server, including ones on your network.",
            Blast::BrowserTabs => {
                "Reads and changes windows, tabs, groups, splits, bookmarks, history and settings."
            }
            Blast::Engine => {
                "Reads full browser state and calls Chromium and WebKit engine services directly."
            }
            Blast::Cdp => "Drives pages through Chrome DevTools: it can read and change them.",
            Blast::ChromeOverrides => "Adds or replaces parts of Ardia's window.",
            Blast::WebViewOrigins => "Shows web pages from these sites inside its panels.",
            Blast::SecretsClipboard => "Keeps its own secrets and reads or writes the clipboard.",
            Blast::PageScripts => {
                "Installs its own Chrome extensions and runs scripts and styles on the sites it lists."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AccessToggle {
    Enabled,
    PrivateWindows,
    Subprocesses,
    ArdiaData,
    Engine,
    UiOverrides,
    WindowRoot,
    TabViewport,
    WebViewOrigins,
    Extensions,
    Scripts,
}

impl AccessToggle {
    pub const ALL: [AccessToggle; 11] = [
        AccessToggle::Enabled,
        AccessToggle::PrivateWindows,
        AccessToggle::Subprocesses,
        AccessToggle::ArdiaData,
        AccessToggle::Engine,
        AccessToggle::UiOverrides,
        AccessToggle::WindowRoot,
        AccessToggle::TabViewport,
        AccessToggle::WebViewOrigins,
        AccessToggle::Extensions,
        AccessToggle::Scripts,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            AccessToggle::Enabled => "enabled",
            AccessToggle::PrivateWindows => "privateWindows",
            AccessToggle::Subprocesses => "subprocesses",
            AccessToggle::ArdiaData => "ardiaData",
            AccessToggle::Engine => "engine",
            AccessToggle::UiOverrides => "uiOverrides",
            AccessToggle::WindowRoot => "windowRoot",
            AccessToggle::TabViewport => "tabViewport",
            AccessToggle::WebViewOrigins => "webviewOrigins",
            AccessToggle::Extensions => "extensions",
            AccessToggle::Scripts => "scripts",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            AccessToggle::Enabled => "Enabled",
            AccessToggle::PrivateWindows => "Private Windows",
            AccessToggle::Subprocesses => "Subprocesses",
            AccessToggle::ArdiaData => "Ardia Data & Config",
            AccessToggle::Engine => "Engine Services",
            AccessToggle::UiOverrides => "UI Overrides",
            AccessToggle::WindowRoot => "Replace the Whole Window",
            AccessToggle::TabViewport => "Show Tabs in Its Panels",
            AccessToggle::WebViewOrigins => "Show Its Web Pages",
            AccessToggle::Extensions => "Chrome Extensions",
            AccessToggle::Scripts => "Page Scripts and Styles",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            AccessToggle::Enabled => {
                "Runs the plugin. Turning it off stops every process it started."
            }
            AccessToggle::PrivateWindows => "Lets its chrome and tab events reach private windows.",
            AccessToggle::Subprocesses => "Lets it start programs on this computer.",
            AccessToggle::ArdiaData => {
                "Lets it read and write Ardia's internal data and config folders (profiles, sessions, history, favicons)."
            }
            AccessToggle::Engine => {
                "Lets it call Ardia's Chromium and WebKit engine services directly."
            }
            AccessToggle::UiOverrides => {
                "Lets it wrap or replace parts of the window, not just add to them."
            }
            AccessToggle::WindowRoot => "Lets it lay out the entire window (window.root).",
            AccessToggle::TabViewport => {
                "Lets it show cached previews and live tabs. Live tabs stay awake while visible."
            }
            AccessToggle::WebViewOrigins => "Lets it show pages from the sites listed above.",
            AccessToggle::Extensions => "Lets it install its bundled Chrome extensions.",
            AccessToggle::Scripts => "Lets it run scripts and styles on the sites listed above.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessItem {
    pub blast: Blast,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleState {
    pub toggle: AccessToggle,
    pub on: bool,
    pub available: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccessDisclosure {
    pub id: String,
    pub title: String,
    pub version: String,
    pub description: String,
    pub items: Vec<AccessItem>,
    pub toggles: Vec<ToggleState>,
    pub running: bool,
    pub needs_review: bool,
    pub problems: Vec<String>,
    pub capability_hash: String,
}

impl AccessDisclosure {
    pub fn groups(&self) -> Vec<(Blast, Vec<&AccessItem>)> {
        Blast::ALL
            .into_iter()
            .filter_map(|blast| {
                let items: Vec<&AccessItem> = self
                    .items
                    .iter()
                    .filter(|item| item.blast == blast)
                    .collect();
                (!items.is_empty()).then_some((blast, items))
            })
            .collect()
    }

    pub fn toggle(&self, toggle: AccessToggle) -> Option<&ToggleState> {
        self.toggles.iter().find(|state| state.toggle == toggle)
    }

    pub fn is_on(&self, toggle: AccessToggle) -> bool {
        self.toggle(toggle).is_some_and(|state| state.on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disclosure() -> AccessDisclosure {
        AccessDisclosure {
            id: "chat".into(),
            title: "Chat".into(),
            items: vec![
                AccessItem {
                    blast: Blast::SecretsClipboard,
                    detail: "secrets".into(),
                },
                AccessItem {
                    blast: Blast::Subprocesses,
                    detail: "opencode".into(),
                },
                AccessItem {
                    blast: Blast::Subprocesses,
                    detail: "git".into(),
                },
            ],
            toggles: vec![ToggleState {
                toggle: AccessToggle::Enabled,
                on: true,
                available: true,
            }],
            ..AccessDisclosure::default()
        }
    }

    #[test]
    fn groups_follow_blast_radius_and_skip_empty_groups() {
        let found = disclosure();
        let groups = found.groups();
        assert_eq!(
            groups.iter().map(|(blast, _)| *blast).collect::<Vec<_>>(),
            vec![Blast::Subprocesses, Blast::SecretsClipboard]
        );
        assert_eq!(groups[0].1.len(), 2);
        assert!(found.is_on(AccessToggle::Enabled));
        assert!(!found.is_on(AccessToggle::WindowRoot));
    }
}
