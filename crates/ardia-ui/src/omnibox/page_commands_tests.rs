use super::*;
use ardia_state::actions::{Action, NewTab, Outcome};
use ardia_state::persistence::session::{LoadOptions, SessionData};
use ardia_state::windows::WindowKind;

const PAGE: &str = "https://example.com/article";
const HISTORY: &str = "ardia://history";

struct World {
    state: BrowserState,
    ids: ardia_state::IdGen,
    window: WindowId,
}

impl World {
    fn on(url: &str) -> Self {
        let mut world = World {
            state: BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 1_000),
            ids: ardia_state::IdGen::with_launch("page-commands"),
            window: WindowId::new("none"),
        };
        world.window = world.open_window(url);
        world
    }

    fn act(&mut self, action: Action) -> Outcome {
        self.state.apply(action, 2_000, &self.ids).unwrap()
    }

    fn open_window(&mut self, url: &str) -> WindowId {
        let window = self
            .act(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            })
            .window
            .unwrap();
        self.open_tab(&window, url);
        window
    }

    fn open_tab(&mut self, window: &WindowId, url: &str) -> TabId {
        let opened = self.act(Action::NewTab {
            window: window.clone(),
            tab: NewTab {
                url: (!url.is_empty()).then(|| url.to_owned()),
                ..NewTab::default()
            },
        });
        let tab = opened.tab.unwrap();
        let shown = self.state.active_tab(window.as_str()).unwrap();
        assert_eq!((&shown.id, shown.url.as_ref()), (&tab, url));
        tab
    }

    fn offered(&self, window: &WindowId, cx: &mut gpui::TestAppContext) -> Vec<String> {
        let mut panel = cx.update(CommandPanel::new);
        panel.action_window = self.state.focus_order.first().cloned();
        cx.update(|cx| panel.refresh_actions(&self.state, cx));
        ids(&panel, &self.state, window)
    }

    fn offers(&self, command: Command, cx: &mut gpui::TestAppContext) -> bool {
        let offered = self.offered(&self.window, cx);
        offered.iter().any(|id| id == command.id())
    }
}

fn ids(panel: &CommandPanel, state: &BrowserState, window: &WindowId) -> Vec<String> {
    let actions = panel.actions_that_run(state, window);
    actions.iter().map(|p| p.action().id.clone()).collect()
}

#[gpui::test]
fn each_page_is_offered_exactly_the_commands_that_run_on_it(cx: &mut gpui::TestAppContext) {
    use Command::*;
    let of_a_page = [
        Capture,
        CaptureVisiblePage,
        CaptureFullPage,
        Print,
        PrintWithSystemDialog,
        SavePage,
    ];
    let of_a_site = [
        ViewSource,
        InstallPageAsApp,
        OpenInApp,
        EmailPageLocation,
        TogglePageEngine,
        HideElement,
        ToggleAdaptiveDarkModeForSite,
    ];
    let of_an_address = [
        BookmarkPage,
        Share,
        CopyUrl,
        CopyUrlAsMarkdown,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        JumpToSelection,
    ];
    let everything: Vec<Command> = [&of_a_page[..], &of_a_site, &of_an_address, &[ToggleReader]]
        .concat()
        .into_iter()
        .filter(|command| command.refusal().is_none())
        .collect();
    let full = World::on(PAGE);
    let on_a_page = full.offered(&full.window, cx);
    for (url, missing) in [
        ("", everything.clone()),
        (
            HISTORY,
            [&of_a_page[..], &of_a_site, &[ToggleReader]].concat(),
        ),
        ("file:///tmp/notes.html", of_a_site.to_vec()),
        (
            "ardia://version/",
            [&of_a_site[..], &[ToggleReader]].concat(),
        ),
        (PAGE, Vec::new()),
    ] {
        let world = World::on(url);
        let offered = world.offered(&world.window, cx);
        let expected: Vec<&String> = on_a_page
            .iter()
            .filter(|id| !missing.iter().any(|command| command.id() == *id))
            .collect();
        assert_eq!(offered.iter().collect::<Vec<_>>(), expected, "on {url:?}");
        for command in &everything {
            let listed = offered.iter().any(|id| id == command.id());
            assert_eq!(listed, !missing.contains(command), "{command:?} on {url:?}");
        }
    }
}

#[gpui::test]
fn the_bar_asks_about_the_page_of_its_own_window(cx: &mut gpui::TestAppContext) {
    let mut world = World::on(PAGE);
    let front = world.open_window("");
    assert_eq!(world.state.focus_order.first(), Some(&front));
    let id = Command::CaptureFullPage.id().to_owned();
    assert!(world.offered(&world.window, cx).contains(&id));
    assert!(!world.offered(&front, cx).contains(&id));
    let without_a_window = WindowId::new(crate::little_search::WINDOW_ID);
    assert!(!world.offered(&without_a_window, cx).contains(&id));
}

#[gpui::test]
fn a_command_of_the_peek_is_offered_over_a_page_it_does_not_run_on(cx: &mut gpui::TestAppContext) {
    let mut world = World::on(HISTORY);
    assert!(!world.offers(Command::Print, cx));
    let source = world.state.active_tab(world.window.as_str()).unwrap();
    let source = source.id.clone();
    world.act(Action::OpenPeek {
        window: world.window.clone(),
        url: PAGE.into(),
        source: Some(source),
    });
    assert!(world.offers(Command::Print, cx));
    assert!(!world.offers(Command::CaptureFullPage, cx));
}

#[gpui::test]
fn the_rows_follow_a_page_that_changes_while_the_bar_is_open(cx: &mut gpui::TestAppContext) {
    let world = World::on("");
    let mut panel = cx.update(CommandPanel::new);
    let id = Command::CaptureFullPage.id().to_owned();
    let mut state = world.state.clone();
    let tab = state.active_tab(world.window.as_str()).unwrap().id.clone();
    for (url, listed) in [("", false), (PAGE, true), (HISTORY, false), (PAGE, true)] {
        let tabs = Arc::make_mut(&mut state.tabs);
        Arc::make_mut(tabs.get_mut(&tab).unwrap()).url = url.into();
        cx.update(|cx| panel.refresh_actions(&state, cx));
        let offered = ids(&panel, &state, &world.window);
        assert_eq!(offered.contains(&id), listed, "on {url:?}");
    }
}

#[gpui::test]
fn a_window_without_a_tab_has_no_page_to_capture(cx: &mut gpui::TestAppContext) {
    let mut world = World::on(PAGE);
    Arc::make_mut(&mut world.state.tabs).clear();
    assert!(world.state.active_tab(world.window.as_str()).is_none());
    assert!(world.offers(Command::NewTab, cx));
    assert!(!world.offers(Command::CaptureFullPage, cx));
}

#[gpui::test]
fn selected_tabs_can_be_copied_from_an_empty_one(cx: &mut gpui::TestAppContext) {
    let mut world = World::on(PAGE);
    let window = world.window.clone();
    let first = world.state.active_tab(window.as_str()).unwrap().id.clone();
    let second = world.open_tab(&window, "https://example.org/");
    let blank = world.open_tab(&window, "");
    let empty = world.open_tab(&window, "");
    assert!(!world.offers(Command::CopyUrl, cx));
    for (tabs, copied) in [
        ([&blank, &empty], false),
        ([&first, &empty], false),
        ([&first, &second], true),
    ] {
        world.act(Action::SelectTabs {
            window: window.clone(),
            tabs: tabs.map(TabId::clone).to_vec(),
        });
        assert_eq!(world.offers(Command::CopyUrl, cx), copied, "{tabs:?}");
    }
    assert!(world.offers(Command::CopyUrlAsMarkdown, cx));
    assert!(!world.offers(Command::Share, cx) || Command::Share.refusal().is_some());
}

#[gpui::test]
fn enter_never_picks_a_capture_that_cannot_run(cx: &mut gpui::TestAppContext) {
    use crate::mock::HostCall;
    use crate::tests::support::Browser;

    let browser = Browser::open(cx);
    for (url, captures) in [(HISTORY, false), (PAGE, true)] {
        browser.new_tab(cx, url);
        browser.keys(cx, "cmd-l");
        browser.typed(cx, "capture full page");
        browser.settle_rows(cx);
        browser.keys(cx, "enter");
        cx.run_until_parked();
        let ran = browser.host.calls().iter().any(|call| {
            matches!(call, HostCall::AppCommand { command, .. } if command == "captureFullPage")
        });
        assert_eq!(ran, captures, "on {url}");
    }
}
