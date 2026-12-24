use std::sync::Arc;

use ardia_state::model::TabPin;
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::WindowKind;
use ardia_state::{Action, GroupPatch, NewTab, ProfileId, ProfilePatch, TabId, WindowId};
use ardia_theme::ProfileColor;
use ardia_ui::{MockUiHost, UiHost};

mod sites;

use sites::*;
pub use sites::{SITES, Site, dress};

struct Space<'a> {
    host: &'a MockUiHost,
    window: &'a WindowId,
    profile: ProfileId,
}

impl Space<'_> {
    fn open(&self, site: &Site, pin: Option<TabPin>) -> TabId {
        let tab = self
            .host
            .store()
            .dispatch(Action::NewTab {
                window: self.window.clone(),
                tab: NewTab {
                    url: Some(site.url.into()),
                    profile: Some(self.profile.clone()),
                    pin,
                    ..Default::default()
                },
            })
            .expect("open demo tab")
            .tab
            .expect("new tab ID");
        site.load(self.host, tab.clone());
        tab
    }

    fn favorites(&self, sites: impl IntoIterator<Item = &'static Site>) {
        for site in sites {
            self.open(site, Some(TabPin::TILE));
        }
    }

    fn folder(&self, name: &str, sites: impl IntoIterator<Item = &'static Site>) {
        let tabs = sites
            .into_iter()
            .map(|site| self.open(site, None))
            .collect();
        self.host
            .store()
            .dispatch(Action::GroupTabs {
                tabs,
                name: name.into(),
                pinned: true,
            })
            .expect("group demo tabs");
    }
}

pub fn host(story: bool) -> (Arc<MockUiHost>, WindowId) {
    let host = MockUiHost::fresh();
    host.dispatch(Action::UpdateSettings {
        patch: SettingsPatch::new()
            .set("addressBar", "sidebar")
            .set("tabLayout", "sidebar")
            .set("sidebarWidth", 256)
            .set("appearance", "light")
            .set("fadeUnloadedTabs", false),
        from_sync: false,
    });
    let window = host
        .open_window(WindowKind::Main, Some(ARDIA.url))
        .expect("open demo window");
    let first = host
        .store()
        .snapshot()
        .active_tab(window.as_str())
        .cloned()
        .expect("initial Ardia tab");
    ARDIA.load(&host, first.id.clone());
    let personal = Space {
        host: &host,
        window: &window,
        profile: first.profile_id.clone(),
    };
    host.dispatch(Action::UpdateProfile {
        profile: personal.profile.clone(),
        patch: ProfilePatch {
            name: Some("Personal".into()),
            color: Some(ProfileColor::Blue),
            icon: Some(Some("symbol:house.fill".into())),
            ..Default::default()
        },
    });
    if story {
        personal.favorites([VIDEO, PHOTOS, MUSIC]);
        personal.folder("Kyoto trip", [INARI]);
        personal.folder("Watchlist", [FILM, GHIBLI]);
        personal.open(GUIDE, None);
        personal.open(MAP, None);
    } else {
        personal.favorites([X, YOUTUBE, INSTAGRAM]);
        personal.folder("Kyoto trip", [KYOTO, AIRBNB]);
        personal.folder("Watchlist", [SPIRITED_AWAY, GHIBLI]);
        personal.open(SPOTIFY, None);
        personal.open(HACKER_NEWS, None);
    }

    let (name, icon) = if story {
        ("Work", "symbol:briefcase.fill")
    } else {
        ("Development", "symbol:terminal.fill")
    };
    let development = Space {
        host: &host,
        window: &window,
        profile: host
            .store()
            .dispatch(Action::CreateProfile {
                name: name.into(),
                color: Some(ProfileColor::Purple),
                icon: Some(icon.into()),
            })
            .expect("create development profile")
            .profile
            .expect("development profile ID"),
    };
    if story {
        development.favorites([EXCALIDRAW, CANIUSE]);
        development.folder("Reference", [TYPESCRIPT, RUST]);
    } else {
        development.favorites([GITHUB, MDN]);
        development.folder("Reference", [RUST, WEBGPU]);
    }
    let guide = development.open(VITE, None);
    development.open(REACT, None);
    if story {
        development.open(TAILWIND, None);
    }
    host.dispatch(Action::ActivateTab { tab: guide });
    host.dispatch(Action::ActivateTab {
        tab: first.id.clone(),
    });
    for group in host.store().snapshot().groups.keys() {
        host.dispatch(Action::UpdateGroup {
            group: group.clone(),
            patch: GroupPatch {
                collapsed: Some(true),
                shown_tab_ids: Some(Vec::new()),
                ..Default::default()
            },
        });
    }
    (host, window)
}
