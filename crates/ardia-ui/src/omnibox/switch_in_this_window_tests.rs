use super::*;
use ardia_state::actions::{Action, Outcome as Done};
use ardia_state::model::{TabPage, TabPin};
use ardia_state::persistence::session::{LoadOptions, SessionData};
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::WindowKind;

const PAGE: &str = "https://github.com/org/repo";
const ELSEWHERE: &str = "https://github.com/org/elsewhere";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Ordinary,
    Row,
    TopApp,
    InFolder,
}

const SHARED: [(Kind, bool); 7] = [
    (Kind::Ordinary, true),
    (Kind::Row, true),
    (Kind::Row, false),
    (Kind::TopApp, true),
    (Kind::TopApp, false),
    (Kind::InFolder, true),
    (Kind::InFolder, false),
];

struct Two {
    state: BrowserState,
    ids: ardia_state::IdGen,
    clock: i64,
    windows: [WindowId; 2],
    copies: [TabId; 2],
}

impl Two {
    fn act(&mut self, action: Action) -> Done {
        self.clock += 1_000;
        self.state.apply(action, self.clock, &self.ids).unwrap()
    }

    fn window(&mut self) -> WindowId {
        self.act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        })
        .window
        .unwrap()
    }

    fn tab(&mut self, window: usize, url: &str) -> TabId {
        let window = self.windows[window].clone();
        self.act(Action::FocusWindow {
            window: window.clone(),
        });
        self.act(Action::NewTab {
            window,
            tab: ardia_state::actions::NewTab {
                url: Some(url.into()),
                ..Default::default()
            },
        })
        .tab
        .unwrap()
    }

    fn open(kind: Kind, sharing: bool, page_in: usize) -> Two {
        let data = SessionData::fresh(LoadOptions::default());
        let mut two = Two {
            state: BrowserState::from_session(data, 1_000),
            ids: ardia_state::IdGen::with_launch("two-windows"),
            clock: 2_000,
            windows: [WindowId::new(""), WindowId::new("")],
            copies: [TabId::new(""), TabId::new("")],
        };
        let patch = SettingsPatch::new().set("shareTabsAcrossWindows", sharing);
        two.act(Action::UpdateSettings {
            patch,
            from_sync: false,
        });
        two.windows = [two.window(), two.window()];
        let page = two.tab(page_in, PAGE);
        match kind {
            Kind::Ordinary => {}
            Kind::Row | Kind::TopApp => {
                let pin = Some(match kind {
                    Kind::Row => TabPin::Row,
                    _ => TabPin::TILE,
                });
                two.act(Action::SetPin {
                    tab: page.clone(),
                    pin,
                });
            }
            Kind::InFolder => {
                two.act(Action::GroupTabs {
                    tabs: vec![page.clone()],
                    name: "Folder".into(),
                    pinned: true,
                });
            }
        }
        for window in [0, 1] {
            two.tab(window, &format!("https://front{window}.example/"));
        }
        let key = two.state.tabs[&page].pin_key().to_owned();
        two.copies = [0, 1].map(|at| {
            let mut tabs = two.state.tabs.values();
            let copy = tabs.find(|t| t.pin_key() == key && t.window_id == two.windows[at]);
            copy.unwrap_or_else(|| panic!("{kind:?}, {sharing}: a copy in window {at}"))
                .id
                .clone()
        });
        two
    }

    fn show_page(&mut self, window: usize) {
        let key = self.state.tabs[&self.copies[0]].pin_key().to_owned();
        let here = &self.windows[window];
        let mut tabs = self.state.tabs.values();
        let own = tabs.find(|t| t.pin_key() == key && t.window_id == *here);
        let own = own.expect("a copy here").id.clone();
        self.show(window, &own);
        let shown = CommandPanel::shown_tab(&self.state, &self.windows[window]);
        let shown = &self.state.tabs[shown.expect("a tab")];
        assert_eq!(shown.pin_key(), key, "the page is on screen");
    }

    fn show(&mut self, window: usize, tab: &TabId) {
        let id = self.windows[window].clone();
        self.act(Action::FocusWindow { window: id });
        self.act(Action::ActivateTab { tab: tab.clone() });
    }

    fn offers(&self, window: usize, text: &str, cx: &mut gpui::TestAppContext) -> Vec<TabId> {
        let mut panel = cx.update(CommandPanel::new);
        panel.open = true;
        for end in 1..=text.len() {
            cx.update(|cx| {
                panel.input.update(cx, |input, cx| {
                    input.set_text(text[..end].to_owned(), false, cx)
                });
                let window = &self.windows[window];
                panel.refresh(&self.state, window, Edit::default(), 90_000, cx);
            });
        }
        let rows = panel.result.items.iter();
        rows.filter_map(|row| match row {
            Suggestion::Page { tab_id, .. } => tab_id.clone(),
            _ => None,
        })
        .collect()
    }

    fn start(&self, window: usize) -> Vec<TabId> {
        let rows = start_rows::open_tab_start(&self.state, &self.windows[window]).items;
        rows.iter()
            .filter_map(|row| match row {
                Suggestion::Page { tab_id, .. } => tab_id.clone(),
                _ => None,
            })
            .collect()
    }
}

fn check(wrong: &mut Vec<String>, right: bool, why: String) {
    if !right {
        wrong.push(why);
    }
}

#[gpui::test]
fn typing_offers_the_copy_in_the_window_that_asks(cx: &mut gpui::TestAppContext) {
    let mut wrong = Vec::new();
    for (kind, sharing) in SHARED {
        for page_in in [0, 1] {
            for asks in [0, 1] {
                let two = Two::open(kind, sharing, page_in);
                let offered = two.offers(asks, "github", cx);
                let why =
                    format!("{kind:?}, sharing {sharing}, page in {page_in}, asked in {asks}");
                let own = two.copies[asks].clone();
                check(&mut wrong, offered == [own], format!("{why}: {offered:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui::test]
fn the_page_already_shown_here_is_never_offered(cx: &mut gpui::TestAppContext) {
    let mut wrong = Vec::new();
    for (kind, sharing) in SHARED {
        for asks in [0, 1] {
            for shown_there_too in [false, true] {
                let mut two = Two::open(kind, sharing, 0);
                let copies = two.copies.clone();
                if shown_there_too {
                    two.show_page(1 - asks);
                }
                two.show_page(asks);
                let offered = two.offers(asks, "github", cx);
                let why = format!("{kind:?}, sharing {sharing}, in {asks}, {shown_there_too}");
                let none = !offered.iter().any(|tab| copies.contains(tab));
                check(&mut wrong, none, format!("{why}: {offered:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

impl Two {
    fn put(&mut self, window: usize, url: &str, page: TabPage) {
        let tabs = Arc::make_mut(&mut self.state.tabs);
        let tab = Arc::make_mut(tabs.get_mut(&self.copies[window]).unwrap());
        (tab.url, tab.page) = (url.into(), page);
    }
}

#[gpui::test]
fn a_page_only_the_other_copy_is_on_is_still_offered_there(cx: &mut gpui::TestAppContext) {
    let mut wrong = Vec::new();
    for kind in [Kind::Row, Kind::TopApp, Kind::InFolder] {
        for (here, there) in [
            (TabPage::ASLEEP, TabPage::ASLEEP),
            (TabPage::ASLEEP, TabPage::LOADED),
            (TabPage::LOADED, TabPage::ASLEEP),
            (TabPage::LOADED, TabPage::LOADED),
        ] {
            for asks in [0, 1] {
                let why = format!("{kind:?}, {:?}, {:?}, in {asks}", here.kind, there.kind);
                let mut two = Two::open(kind, false, 0);
                two.put(asks, PAGE, here.clone());
                two.put(1 - asks, ELSEWHERE, there.clone());
                let other = two.offers(asks, "elsewhere", cx);
                let right = other == [two.copies[1 - asks].clone()];
                check(
                    &mut wrong,
                    right,
                    format!("{why}, the other page: {other:?}"),
                );
                let own = two.offers(asks, "org/repo", cx);
                let right = own == [two.copies[asks].clone()];
                check(&mut wrong, right, format!("{why}, its own page: {own:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui::test]
fn a_tab_that_is_only_in_the_other_window_is_still_offered(cx: &mut gpui::TestAppContext) {
    let mut two = Two::open(Kind::Row, false, 0);
    let alone = two.tab(1, "https://alone.example/");
    let front = two.tab(1, "https://front.example/");
    two.show(1, &front);
    assert_eq!(two.offers(0, "alone", cx), [alone]);
}

#[gpui::test]
fn the_list_before_typing_shows_each_tab_once(_cx: &mut gpui::TestAppContext) {
    let mut wrong = Vec::new();
    for (kind, sharing) in SHARED {
        for asks in [0, 1] {
            let mut two = Two::open(kind, sharing, 0);
            let why = format!("{kind:?}, sharing {sharing}, asked in {asks}");
            let copies = two.copies.clone();
            let listed = |two: &Two| -> Vec<TabId> {
                let mut rows = two.start(asks);
                rows.retain(|tab| copies.contains(tab));
                rows
            };
            let before = listed(&two);
            let right = before == [copies[asks].clone()];
            check(&mut wrong, right, format!("{why}: {before:?}"));
            two.show_page(asks);
            let shown = listed(&two);
            let none = shown.is_empty();
            check(&mut wrong, none, format!("{why}, on screen: {shown:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[gpui::test]
fn search_tabs_still_lists_the_other_windows_pinned_tabs(_cx: &mut gpui::TestAppContext) {
    use crate::sidebar::search_tabs::{RowKind, candidates};
    for kind in [Kind::Row, Kind::TopApp, Kind::InFolder] {
        for asks in [0, 1] {
            let two = Two::open(kind, false, 0);
            let window = two.windows[asks].as_str();
            let (open, _) = candidates(&two.state, window);
            let ids = open.iter().filter_map(|row| match &row.kind {
                RowKind::Tab { id, .. } => Some(id),
                RowKind::Closed { .. } => None,
            });
            let copies = ids.filter(|id| two.copies.contains(id)).count();
            assert_eq!(copies, 2, "{kind:?}, asked in {asks}");
        }
    }
}

#[gpui::test]
fn of_two_separate_tabs_on_one_address_this_windows_comes_first(cx: &mut gpui::TestAppContext) {
    for asks in [0, 1] {
        let mut two = Two::open(Kind::Row, false, 0);
        let twins = [0, 1].map(|window| {
            let twin = two.tab(window, "https://twin.example/");
            let front = two.tab(window, "https://front.example/");
            two.show(window, &front);
            twin
        });
        assert_eq!(two.offers(asks, "twin", cx), [twins[asks].clone()]);
        let second = two.tab(asks, "https://twin.example/");
        let offered = two.offers(asks, "twin", cx);
        assert_eq!(offered, [twins[asks].clone()], "{second:?} is on screen");
        two.show(asks, &twins[asks]);
        let offered = two.offers(asks, "twin", cx);
        assert_eq!(offered, [second], "a second tab here is still offered");
    }
}

#[gpui::test]
fn with_switch_to_open_tabs_first_off_the_own_copy_is_listed_too(cx: &mut gpui::TestAppContext) {
    for (kind, sharing) in SHARED {
        for asks in [0, 1] {
            let mut two = Two::open(kind, sharing, 0);
            two.act(Action::UpdateSettings {
                patch: SettingsPatch::new().set("commandBarSwitchToTab", false),
                from_sync: false,
            });
            let offered = two.offers(asks, "github", cx);
            assert_eq!(offered, [two.copies[asks].clone()], "{kind:?}, {asks}");
            two.show_page(asks);
            assert!(
                two.offers(asks, "github", cx).is_empty(),
                "{kind:?}, {asks}"
            );
        }
    }
}

#[gpui::test]
fn nothing_of_a_private_window_or_another_profile_is_offered(cx: &mut gpui::TestAppContext) {
    for sharing in [false, true] {
        let mut two = Two::open(Kind::Row, sharing, 0);
        let work = two.act(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        });
        let work = work.profile.expect("a profile");
        for (kind, profile) in [
            (WindowKind::Incognito, None),
            (WindowKind::Main, Some(work)),
        ] {
            let done = two.act(Action::OpenWindow {
                kind,
                profile,
                url: Some("https://secret.example/".into()),
                frame: None,
            });
            let hidden = done.window.expect("a window");
            for asks in [0, 1] {
                assert!(two.offers(asks, "secret", cx).is_empty(), "{kind:?}");
            }
            two.windows[1] = hidden;
            assert!(two.offers(1, "github", cx).is_empty(), "{kind:?}");
            two.windows[1] = two.state.tabs[&two.copies[1]].window_id.clone();
        }
    }
}
