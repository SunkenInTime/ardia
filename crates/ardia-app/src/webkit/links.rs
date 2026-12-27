use std::time::{Duration, Instant};

use ardia_state::actions::PageUpdate;
use ardia_state::model::PageEngine;
use ardia_state::splits::{SplitSide, SplitView};
use ardia_state::tabs::Tab;
use ardia_state::windows::{BrowserWindow, WindowKind};
use ardia_state::{Action, BrowserState, TabId, WindowId};
use ardia_ui::{HostCommand, UiHost};

use crate::coordinator::AppCoordinator;
use crate::link_clicks::since_input;
use crate::links::{LinkOptions, existing_tab};
use crate::new_tab_links::{LinkRoute, click_keys, leaves_site, route};
use crate::peek_links::{
    KEY_OPTION, KEY_SHIFT, LinkAction, MouseUp, last_mouse_up, link_action, link_keys,
    peek_test_hooks, peeks_other_sites, spend_mouse_up, spend_mouse_up_of, web_url,
};
use crate::webkit::{NewTabClick, page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkClick {
    pub keys: u8,
    pub main_frame: bool,
}

fn action_for(
    state: &BrowserState,
    tab: &TabId,
    url: &str,
    click: LinkClick,
) -> Option<LinkAction> {
    let source = state.tab(tab.as_str())?;
    let window = state.window(source.window_id.as_str())?;
    if window.kind != WindowKind::Main || source.live.peek || !web_url(url) {
        return None;
    }
    let (peek, split) = link_keys(state);
    const BOTH: u8 = KEY_OPTION | KEY_SHIFT;
    let action = match click.keys {
        0 => (click.main_frame && peeks_other_sites(state, tab) && leaves_site(url, &source.url))
            .then_some(LinkAction::Peek),
        KEY_SHIFT => link_action("shift", peek, split),
        KEY_OPTION => link_action("alt", peek, split),
        BOTH => link_action("altShift", peek, split),
        _ => None,
    };
    action.filter(|action| *action != LinkAction::Split || split_has_room(state, window))
}

fn beside(state: &BrowserState, tab: &TabId) -> Option<(WindowId, TabId)> {
    let window = &state.tab(tab.as_str())?.window_id;
    let front = state.active_tab(window.as_str())?.id.clone();
    Some((window.clone(), front))
}

fn split_has_room(state: &BrowserState, window: &BrowserWindow) -> bool {
    window.active_tab().is_some_and(|anchor| {
        let split = state.split_of(anchor.as_str()).map(|split| &**split);
        SplitView::can_insert(split, anchor.as_str(), SplitSide::Right)
    })
}

pub fn new_tab_click(held: u8, now: Instant) -> Option<NewTabClick> {
    let mouse = last_mouse_up();
    let keys = mouse_click(held, &mouse, since_input(now), now, peek_test_hooks())?;
    let seq = mouse.seq;
    Some(NewTabClick { keys, seq })
}

fn mouse_click(
    held: u8,
    mouse: &MouseUp,
    since_input: Option<Duration>,
    now: Instant,
    test_hooks: bool,
) -> Option<u8> {
    let since_click = mouse.at.map(|at| now.saturating_duration_since(at));
    let pressed_since = since_input < since_click;
    let mouse = MouseUp {
        pressed_since: mouse.pressed_since || pressed_since,
        ..*mouse
    };
    click_keys(&mouse, now, test_hooks).map(|keys| keys | held)
}

fn popup_route(
    state: &BrowserState,
    opener: &Tab,
    url: &str,
    background: bool,
    click: Option<u8>,
) -> LinkRoute {
    let disposition = match (background, click) {
        (true, _) => "background_tab",
        (false, Some(KEY_SHIFT)) => "window",
        (false, _) => "foreground_tab",
    };
    route(
        state,
        &opener.window_id,
        Some(&opener.id),
        url,
        disposition,
        click,
    )
}

impl AppCoordinator {
    pub fn open_webkit_link(&self, tab: &TabId, url: &str, click: LinkClick) -> bool {
        let state = self.store().snapshot();
        let Some(action) = action_for(&state, tab, url, click) else {
            return false;
        };
        spend_mouse_up();
        let clicked_beside = beside(&state, tab);
        let (tab, url) = (tab.clone(), url.to_owned());
        self.post(move |app| {
            let now_beside = beside(&app.store().snapshot(), &tab);
            match now_beside {
                Some((window, front))
                    if action == LinkAction::Split
                        && front != tab
                        && clicked_beside.is_some_and(|(_, clicked)| clicked != front) =>
                {
                    log::debug!("{front} came in front of {tab}, so its split link opens in it");
                    app.send(HostCommand::Navigate(window, tab, url));
                }
                _ => app.open_link(tab, action, url, None),
            }
        });
        true
    }

    pub(crate) fn adopt_webkit_popup(
        &self,
        opener: &Tab,
        held: &str,
        url: String,
        background: bool,
        click: Option<NewTabClick>,
    ) {
        let (keys, click) = (click.map(|c| c.keys), click.map(|c| c.seq));
        let route = popup_route(&self.store().snapshot(), opener, &url, background, keys);
        match route {
            LinkRoute::Peek if page::holds(held) => {
                self.peek_webkit_popup(opener, held, url, click)
            }
            LinkRoute::LittleArdia if page::holds(held) => {
                self.little_ardia_takes_webkit_popup(opener, held, url, click)
            }
            LinkRoute::TryExisting
                if page::holds(held) && self.shows_existing_tab(opener, &url) =>
            {
                spend_mouse_up_of(click);
                page::drop_held(held);
            }
            LinkRoute::InPlace => {
                page::drop_held(held);
                self.send(HostCommand::Navigate(
                    opener.window_id.clone(),
                    opener.id.clone(),
                    url,
                ));
            }
            _ => self.adopt_held_tab(
                opener.window_id.clone(),
                opener.profile_id.clone(),
                Some(opener.id.clone()),
                held,
                url,
                background,
            ),
        }
    }

    fn shows_existing_tab(&self, opener: &Tab, url: &str) -> bool {
        existing_tab(
            &self.store().snapshot(),
            &opener.window_id,
            &opener.profile_id,
            url,
            opener.container_id.as_ref(),
            Some(&opener.id),
            LinkOptions::default(),
        )
        .is_some_and(|target| self.activate_link_tab(target))
    }

    fn little_ardia_takes_webkit_popup(
        &self,
        opener: &Tab,
        held: &str,
        url: String,
        click: Option<u64>,
    ) {
        let opened = self.dispatch_quietly(Action::OpenWindow {
            kind: WindowKind::LittleArdia,
            profile: Some(opener.profile_id.clone()),
            url: None,
            frame: None,
        });
        let Some(tab) = opened.and_then(|outcome| outcome.tab) else {
            page::drop_held(held);
            return;
        };
        spend_mouse_up_of(click);
        self.give_opener_container(&tab, Some(&opener.id));
        self.dispatch_quietly(Action::UpdatePage {
            tab: tab.clone(),
            update: PageUpdate {
                url: Some(url.clone()),
                ..PageUpdate::default()
            },
        });
        self.note_page_made_tab(&tab, PageEngine::Webkit);
        self.give_held_page(&tab, held, &url);
    }

    fn peek_webkit_popup(&self, opener: &Tab, held: &str, url: String, click: Option<u64>) {
        let opened = self.dispatch_quietly(Action::OpenPeek {
            window: opener.window_id.clone(),
            url: url.clone(),
            source: Some(opener.id.clone()),
        });
        let Some(peek) = opened.and_then(|outcome| outcome.tab) else {
            page::drop_held(held);
            return;
        };
        spend_mouse_up_of(click);
        self.bridge.lock().set_link_peek(&peek, Instant::now());
        self.note_page_made_tab(&peek, PageEngine::Webkit);
        self.give_held_page(&peek, held, &url);
    }
}

#[cfg(test)]
mod tests {
    use ardia_state::ids::IdGen;
    use ardia_state::persistence::session::{LoadOptions, SessionData};
    use ardia_state::settings::SettingsPatch;

    use super::*;
    use crate::peek_links::{KEY_COMMAND, KEY_CONTROL};

    const SAME: &str = "https://page.example/more";
    const OTHER: &str = "https://other.example/";

    struct Page {
        state: BrowserState,
        ids: IdGen,
        tab: TabId,
    }

    impl Page {
        fn in_window(kind: WindowKind) -> Self {
            let ids = IdGen::with_launch("webkit-links");
            let mut state =
                BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 1);
            let window = state
                .apply(
                    Action::OpenWindow {
                        kind,
                        profile: None,
                        url: Some("https://page.example/".into()),
                        frame: None,
                    },
                    2,
                    &ids,
                )
                .expect("a window")
                .window
                .expect("its id");
            let tab = state.active_tab(window.as_str()).expect("a tab").id.clone();
            Self { state, ids, tab }
        }

        fn act(&mut self, action: Action) {
            self.state.apply(action, 2, &self.ids).expect("the action");
        }

        fn set(&mut self, key: &str, value: impl Into<serde_json::Value>) {
            self.act(Action::UpdateSettings {
                patch: SettingsPatch::new().set(key, value.into()),
                from_sync: false,
            });
        }

        fn pin(&mut self) {
            self.act(Action::SetPin {
                tab: self.tab.clone(),
                pin: Some(ardia_state::model::TabPin::Row),
            });
            assert!(self.listed().pin.is_some());
        }

        fn listed(&self) -> &Tab {
            self.state.tab(self.tab.as_str()).expect("the tab")
        }

        fn beside(&self, url: &str, keys: u8) -> Option<LinkAction> {
            let main_frame = true;
            action_for(&self.state, &self.tab, url, LinkClick { keys, main_frame })
        }

        fn popup(&self, background: bool, click: Option<u8>) -> LinkRoute {
            popup_route(&self.state, self.listed(), OTHER, background, click)
        }
    }

    #[test]
    fn only_the_chosen_keys_open_a_webkit_link_beside_its_page() {
        let mut page = Page::in_window(WindowKind::Main);
        for url in [SAME, OTHER] {
            assert_eq!(page.beside(url, KEY_SHIFT), Some(LinkAction::Peek));
            assert_eq!(
                page.beside(url, KEY_SHIFT | KEY_OPTION),
                Some(LinkAction::Split)
            );
            for keys in [0, KEY_COMMAND, KEY_CONTROL, KEY_SHIFT | KEY_COMMAND] {
                assert_eq!(page.beside(url, keys), None, "{url} {keys}");
            }
        }
        assert_eq!(page.beside("mailto:a@b.example", KEY_SHIFT), None);
        page.set("peekModifier", "off");
        assert_eq!(page.beside(OTHER, KEY_SHIFT), None);
    }

    #[test]
    fn a_pinned_webkit_page_peeks_only_links_that_leave_its_site() {
        let mut page = Page::in_window(WindowKind::Main);
        assert_eq!(page.beside(OTHER, 0), None);
        page.pin();
        assert_eq!(page.beside(OTHER, 0), Some(LinkAction::Peek));
        assert_eq!(page.beside(SAME, 0), None);
        let framed = LinkClick {
            keys: 0,
            main_frame: false,
        };
        assert_eq!(action_for(&page.state, &page.tab, OTHER, framed), None);
        page.set("peekLinksToOtherSites", false);
        assert_eq!(page.beside(OTHER, 0), None);
    }

    #[test]
    fn a_clicked_webkit_new_tab_link_follows_the_setting() {
        let mut page = Page::in_window(WindowKind::Main);
        assert_eq!(page.popup(false, Some(0)), LinkRoute::Peek);
        assert_eq!(page.popup(false, Some(KEY_SHIFT)), LinkRoute::Peek);
        assert_eq!(page.popup(true, Some(KEY_COMMAND)), LinkRoute::Tab);
        assert_eq!(page.popup(false, None), LinkRoute::Tab, "no click, no peek");
        page.set("newTabLinksOpenIn", "tab");
        assert_ne!(page.popup(false, Some(0)), LinkRoute::Peek);
    }

    #[test]
    fn a_webkit_new_tab_link_counts_the_mouse_click_that_opened_it_and_no_other() {
        let page = Page::in_window(WindowKind::Main);
        let now = Instant::now();
        let ago = |ms| now - Duration::from_millis(ms);
        let opened = |held: Option<u8>, keys, clicked, pressed| {
            let mouse = MouseUp {
                at: clicked,
                keys,
                seq: 1,
                ..MouseUp::default()
            };
            let since_input = Some(now.saturating_duration_since(pressed));
            let click = held.and_then(|held| mouse_click(held, &mouse, since_input, now, false));
            page.popup(false, click)
        };
        let click = ago(20);
        assert_eq!(opened(Some(0), 0, Some(click), click), LinkRoute::Peek);
        for keys in [KEY_OPTION, KEY_COMMAND] {
            assert_eq!(opened(Some(0), keys, Some(click), click), LinkRoute::Tab);
        }
        assert_eq!(opened(None, 0, Some(click), click), LinkRoute::Tab);
        let shifted = Some(ago(900));
        assert_eq!(
            opened(Some(0), KEY_SHIFT, shifted, ago(10)),
            LinkRoute::Tab,
            "Enter soon after a shift-click"
        );
        assert_eq!(
            opened(Some(0), 0, None, ago(10)),
            LinkRoute::Tab,
            "a click that already opened a peek"
        );
        assert_eq!(
            opened(Some(0), 0, Some(ago(60_000)), ago(60_000)),
            LinkRoute::Tab
        );
    }

    #[test]
    fn a_key_pressed_after_a_webkit_click_was_taken_changes_nothing() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let page = Page::in_window(WindowKind::Main);
        let clicked = Instant::now();
        crate::peek_links::note_mouse_up(KEY_SHIFT, clicked);
        let taken = new_tab_click(KEY_SHIFT, clicked).map(|click| click.keys);
        assert_eq!(taken, Some(KEY_SHIFT));
        crate::link_clicks::note_input(clicked + Duration::from_millis(5));
        assert_eq!(page.popup(false, taken), LinkRoute::Peek);
        assert_eq!(new_tab_click(0, clicked + Duration::from_millis(6)), None);
    }

    #[test]
    fn a_webkit_split_link_follows_the_link_once_the_split_is_full() {
        let mut page = Page::in_window(WindowKind::Main);
        let keys = KEY_OPTION | KEY_SHIFT;
        let window = page.listed().window_id.clone();
        let mut panes = 1;
        while page.beside(OTHER, keys) == Some(LinkAction::Split) {
            page.act(Action::OpenSplitPane {
                window: window.clone(),
                side: SplitSide::Right,
                url: Some(OTHER.into()),
            });
            panes += 1;
            assert!(panes <= ardia_state::splits::MAX_SPLIT_PANES);
            page.tab = page
                .state
                .active_tab(window.as_str())
                .expect("a pane")
                .id
                .clone();
        }
        assert_eq!(panes, ardia_state::splits::MAX_SPLIT_PANES);
        assert_eq!(page.beside(OTHER, KEY_SHIFT), Some(LinkAction::Peek));
    }

    #[test]
    fn webkit_links_in_other_windows_and_peeks_stay_where_they_are() {
        for kind in [WindowKind::Incognito, WindowKind::LittleArdia] {
            let page = Page::in_window(kind);
            assert_eq!(page.beside(OTHER, KEY_SHIFT), None, "{kind:?}");
            assert_ne!(page.popup(false, Some(0)), LinkRoute::Peek, "{kind:?}");
        }
        let mut page = Page::in_window(WindowKind::Main);
        let window = page.listed().window_id.clone();
        page.act(Action::OpenPeek {
            window,
            url: OTHER.into(),
            source: Some(page.tab.clone()),
        });
        page.tab = page
            .state
            .tabs
            .values()
            .find(|tab| tab.live.peek)
            .expect("the peek")
            .id
            .clone();
        assert_eq!(page.beside(SAME, KEY_SHIFT), None);
        assert_eq!(page.popup(false, Some(0)), LinkRoute::Tab);
    }

    struct Opener {
        world: crate::tab_lifecycle::tests::World,
        tab: Tab,
    }

    fn opener(key: &str, value: &str) -> Opener {
        let world = crate::tab_lifecycle::tests::World::new(1);
        world.app.dispatch_quietly(Action::UpdateSettings {
            patch: SettingsPatch::new().set(key, value),
            from_sync: false,
        });
        let state = world.app.store().snapshot();
        let tab = state
            .tab(world.hidden[0].as_str())
            .expect("a tab")
            .as_ref()
            .clone();
        Opener { world, tab }
    }

    #[test]
    fn a_webkit_new_tab_link_switches_to_the_tab_that_already_shows_it() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let opener = opener("switchToExistingTab", "sameWindow");
        let app = &opener.world.app;
        app.dispatch_quietly(Action::UpdateSettings {
            patch: SettingsPatch::new().set("newTabLinksOpenIn", "tab"),
            from_sync: false,
        });
        assert!(
            !app.shows_existing_tab(&opener.tab, OTHER),
            "nothing shows it yet"
        );
        let shown = app
            .dispatch_quietly(Action::NewTab {
                window: opener.tab.window_id.clone(),
                tab: ardia_state::actions::NewTab {
                    url: Some(OTHER.into()),
                    profile: Some(opener.tab.profile_id.clone()),
                    background: true,
                    ..ardia_state::actions::NewTab::default()
                },
            })
            .and_then(|outcome| outcome.tab)
            .expect("the open tab");
        app.dispatch_quietly(Action::ActivateTab {
            tab: opener.tab.id.clone(),
        });
        let state = app.store().snapshot();
        let before = state.tabs.len();
        assert_eq!(
            popup_route(&state, &opener.tab, OTHER, false, Some(0)),
            LinkRoute::TryExisting
        );
        let click = Some(NewTabClick { keys: 0, seq: 0 });
        app.adopt_webkit_popup(&opener.tab, "held-gone", OTHER.into(), false, click);
        let state = app.store().snapshot();
        assert_eq!(state.tabs.len(), before);
        assert_eq!(
            state
                .active_tab(opener.tab.window_id.as_str())
                .map(|tab| &tab.id),
            Some(&opener.tab.id),
            "a page that already closed itself switches nothing"
        );
        assert!(app.shows_existing_tab(&opener.tab, OTHER));
        let state = app.store().snapshot();
        assert_eq!(state.tabs.len(), before);
        assert_eq!(
            state
                .active_tab(opener.tab.window_id.as_str())
                .map(|tab| &tab.id),
            Some(&shown)
        );
    }

    #[test]
    fn a_webkit_new_tab_link_opens_in_little_ardia_when_chosen() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let _offering = crate::race_lab::offer_webkit();
        let opener = opener("newTabLinksOpenIn", "littleArdia");
        let app = &opener.world.app;
        let state = app.store().snapshot();
        assert_eq!(
            popup_route(&state, &opener.tab, OTHER, false, Some(0)),
            LinkRoute::LittleArdia
        );
        app.little_ardia_takes_webkit_popup(&opener.tab, "held-nowhere", OTHER.into(), None);
        let state = app.store().snapshot();
        let little: Vec<_> = state
            .tabs
            .values()
            .filter(|tab| {
                state
                    .window(tab.window_id.as_str())
                    .is_some_and(|window| window.kind == WindowKind::LittleArdia)
            })
            .collect();
        assert_eq!(little.len(), 1);
        assert_eq!(little[0].url, OTHER);
        assert_eq!(little[0].profile_id, opener.tab.profile_id);
        assert_eq!(little[0].page.made_by, Some(PageEngine::Webkit));
    }

    type Taker = fn(&AppCoordinator, &Tab, &str, String, Option<u64>);

    const TAKERS: [(&str, Taker); 2] = [
        (
            "littleArdia",
            AppCoordinator::little_ardia_takes_webkit_popup,
        ),
        ("peek", AppCoordinator::peek_webkit_popup),
    ];

    #[test]
    fn a_click_made_while_the_link_before_it_opens_keeps_its_keys() {
        let mut lost = Vec::new();
        for (opens_in, taker) in TAKERS {
            let _scope = crate::control_scope::ControlScope::isolated();
            let _offering = crate::race_lab::offer_webkit();
            let opener = opener("newTabLinksOpenIn", opens_in);
            let first = Instant::now();
            crate::peek_links::note_mouse_up(0, first);
            let click = new_tab_click(0, first);
            assert_eq!(click.map(|click| click.keys), Some(0));
            let second = first + Duration::from_millis(5);
            crate::peek_links::note_mouse_down();
            crate::peek_links::note_mouse_up(KEY_SHIFT, second);
            let app = &opener.world.app;
            let seq = click.map(|click| click.seq);
            taker(app, &opener.tab, "held-nowhere", OTHER.into(), seq);
            let kept = new_tab_click(0, second).map(|click| click.keys);
            if kept != Some(KEY_SHIFT) {
                lost.push((opens_in, kept));
            }
        }
        assert!(lost.is_empty(), "{lost:?}");
    }

    #[test]
    fn one_click_that_opens_two_links_is_used_up_by_the_first() {
        for (opens_in, taker) in TAKERS {
            let _scope = crate::control_scope::ControlScope::isolated();
            let _offering = crate::race_lab::offer_webkit();
            let opener = opener("newTabLinksOpenIn", opens_in);
            let app = &opener.world.app;
            let clicked = Instant::now();
            crate::peek_links::note_mouse_up(0, clicked);
            let [one, two] = [(); 2].map(|()| new_tab_click(0, clicked));
            assert!(one.is_some() && one == two, "{opens_in}: one click");
            for click in [one, two] {
                let state = app.store().snapshot();
                let keys = click.map(|click| click.keys);
                let route = popup_route(&state, &opener.tab, OTHER, false, keys);
                assert_ne!(route, LinkRoute::Tab, "{opens_in}");
                let seq = click.map(|click| click.seq);
                taker(app, &opener.tab, "held-nowhere", OTHER.into(), seq);
                let later = new_tab_click(0, clicked);
                assert_eq!(later, None, "{opens_in}: a later link finds no click");
            }
        }
    }

    struct Clicked {
        app: std::sync::Arc<AppCoordinator>,
        window: WindowId,
        tab: TabId,
    }

    const LINK: &str = "https://page.example/split";

    impl Clicked {
        fn new(launch: &str) -> Self {
            let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
                launch,
            )));
            let engine = std::sync::Arc::new(ardia_engine::MockBrowserEngine::started());
            let app = AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
            app.set_waker(|| {});
            app.start();
            let window = app.store().snapshot().window_order[0].clone();
            let tab = Self::open(&app, &window, "https://page.example/");
            let clicked = Self { app, window, tab };
            clicked.settle();
            clicked
        }

        fn open(app: &AppCoordinator, window: &WindowId, url: &str) -> TabId {
            app.store()
                .dispatch(Action::NewTab {
                    window: window.clone(),
                    tab: ardia_state::actions::NewTab {
                        url: Some(url.into()),
                        ..ardia_state::actions::NewTab::default()
                    },
                })
                .expect("a tab")
                .tab
                .expect("its id")
        }

        fn settle(&self) {
            for _ in 0..12 {
                self.app.poll_parked();
                if self.app.pump().rounds == 0 && self.app.poll_parked() == 0 {
                    break;
                }
            }
        }

        fn split_click(&self) {
            let click = LinkClick {
                keys: KEY_OPTION | KEY_SHIFT,
                main_frame: true,
            };
            assert!(self.app.open_webkit_link(&self.tab, LINK, click));
        }

        fn url(&self) -> String {
            let state = self.app.store().snapshot();
            state.tab(self.tab.as_str()).expect("the tab").url.clone()
        }
    }

    #[test]
    fn a_webkit_split_link_never_opens_beside_a_tab_that_came_in_front_after_the_click() {
        let clicked = Clicked::new("webkit-split-moved");
        clicked.split_click();
        let other = Clicked::open(&clicked.app, &clicked.window, OTHER);
        clicked.settle();
        let state = clicked.app.store().snapshot();
        assert!(state.split_of(other.as_str()).is_none(), "beside the other");
        assert!(state.split_of(clicked.tab.as_str()).is_none());
        assert_eq!(clicked.url(), LINK, "the link isn't lost");
        let front = state.active_tab(clicked.window.as_str()).map(|t| &t.id);
        assert_eq!(front, Some(&other), "and the person stays where they went");
    }

    #[test]
    fn a_webkit_split_link_opens_beside_its_tab_when_nothing_moved() {
        let clicked = Clicked::new("webkit-split-still");
        clicked.split_click();
        clicked.settle();
        let state = clicked.app.store().snapshot();
        let split = state.split_of(clicked.tab.as_str()).expect("a split");
        assert_eq!(split.tab_ids().len(), 2);
        assert_eq!(clicked.url(), "https://page.example/");
    }
}
