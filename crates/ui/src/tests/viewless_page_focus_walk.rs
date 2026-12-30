use gpui::{MouseButton, TestAppContext, point, px};
use state::TabId;
use state::windows::Popover;

use super::bookmarks_menu_page_focus::{BOOKMARK, MENU, press, viewless_page_under_a_bar};
use super::support::{Browser, activate, advance_frames as frames, send_and_park as send};
use crate::msg::{MenuTarget, Msg};

const STEPS: usize = 3;
const PARTS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    First,
    Second,
    Commit,
    Popover,
    ClosePopover,
    Menu,
    CloseMenu,
    LeaveWindow,
    Frame,
}

const ALL: [Step; 9] = [
    Step::First,
    Step::Second,
    Step::Commit,
    Step::Popover,
    Step::ClosePopover,
    Step::Menu,
    Step::CloseMenu,
    Step::LeaveWindow,
    Step::Frame,
];

fn step_index(code: usize, at: usize) -> usize {
    code / ALL.len().pow(at as u32) % ALL.len()
}

fn codes_in(part: usize) -> Vec<usize> {
    (0..ALL.len().pow(STEPS as u32))
        .filter(|code| (0..STEPS).map(|at| step_index(*code, at)).sum::<usize>() % PARTS == part)
        .collect()
}

fn open_tab_menu(browser: &Browser, cx: &mut TestAppContext) {
    let target = MenuTarget::Tab(browser.active());
    send(
        browser,
        cx,
        Msg::Menu(Some((target, point(px(60.), px(80.))))),
    );
}

fn take(browser: &Browser, cx: &mut TestAppContext, tabs: &[TabId; 2], step: Step) {
    match step {
        Step::First => browser.activate_tab(cx, &tabs[0]),
        Step::Second => browser.activate_tab(cx, &tabs[1]),
        Step::Commit => {
            let shown = browser.active();
            browser.host.commit_document(browser.window.clone(), shown);
            cx.run_until_parked();
        }
        Step::Popover => browser.set_popover(cx, Some(Popover::Downloads)),
        Step::ClosePopover => browser.set_popover(cx, None),
        Step::Menu => open_tab_menu(browser, cx),
        Step::CloseMenu => send(browser, cx, Msg::Menu(None)),
        Step::LeaveWindow => browser.visual(cx).deactivate_window(),
        Step::Frame => frames(browser, cx, 1),
    }
}

fn popover_open(browser: &Browser) -> bool {
    browser
        .state()
        .window(browser.window.as_str())
        .is_some_and(|window| window.chrome.popover.is_some())
}

fn undo(browser: &Browser, cx: &mut TestAppContext, path: &[Step]) {
    if path.contains(&Step::LeaveWindow) {
        activate(cx, browser.handle.into());
    }
    let menu = path
        .iter()
        .rfind(|step| matches!(step, Step::Menu | Step::CloseMenu));
    if menu == Some(&Step::Menu) {
        send(browser, cx, Msg::Menu(None));
    }
    if popover_open(browser) {
        frames(browser, cx, 1);
        let before = browser.host.page_focus_asks().len();
        frames(browser, cx, 3);
        assert_eq!(
            browser.host.page_focus_asks().len(),
            before,
            "an open popover keeps the keyboard: {path:?}"
        );
    }
    browser.set_popover(cx, None);
    frames(browser, cx, 6);
}

fn walk(cx: &mut TestAppContext, part: usize) {
    let browser = Browser::open_with(cx, |host| host.enable_viewless_page_slots());
    activate(cx, browser.handle.into());
    let tabs = [
        browser.new_tab(cx, "https://first.example/"),
        browser.new_tab(cx, "https://second.example/"),
    ];
    browser.redraw(cx);
    browser.settle_rows(cx);
    undo(&browser, cx, &[]);
    let mut owed = 0;
    for code in codes_in(part) {
        let path: Vec<Step> = (0..STEPS).map(|at| ALL[step_index(code, at)]).collect();
        browser.activate_tab(cx, &tabs[1]);
        undo(&browser, cx, &[]);
        let mut asked_before = None;
        for step in &path {
            let shown = browser.active();
            let before = browser.host.page_focus_asks().len();
            take(&browser, cx, &tabs, *step);
            if browser.active() != shown {
                asked_before = Some(before);
            }
        }
        undo(&browser, cx, &path);
        let Some(before) = asked_before else {
            continue;
        };
        owed += 1;
        let asks = browser.host.page_focus_asks().split_off(before);
        assert_eq!(
            asks.last(),
            Some(&browser.active()),
            "the shown page gets the keyboard: {path:?}, asks {asks:?}"
        );
    }
    assert!(owed > 66, "only {owed} paths owed a page the keyboard");
}

#[test]
fn the_three_parts_walk_every_path_exactly_once() {
    let parts = [0, 1, 2].map(codes_in);
    assert_eq!(parts.each_ref().map(Vec::len), [243; PARTS]);
    let mut walked = parts.concat();
    walked.sort_unstable();
    assert_eq!(walked, (0..729).collect::<Vec<_>>());
}

#[gpui::test]
fn a_page_switched_to_gets_the_keyboard_once_nothing_covers_it_in_the_first_third_of_paths(
    cx: &mut TestAppContext,
) {
    walk(cx, 0);
}

#[gpui::test]
fn a_page_switched_to_gets_the_keyboard_once_nothing_covers_it_in_the_second_third_of_paths(
    cx: &mut TestAppContext,
) {
    walk(cx, 1);
}

#[gpui::test]
fn a_page_switched_to_gets_the_keyboard_once_nothing_covers_it_in_the_last_third_of_paths(
    cx: &mut TestAppContext,
) {
    walk(cx, 2);
}

#[gpui::test]
fn a_page_switched_to_under_a_popover_waits_for_it_to_close(cx: &mut TestAppContext) {
    let browser = Browser::open_with(cx, |host| host.enable_viewless_page_slots());
    activate(cx, browser.handle.into());
    let first = browser.new_tab(cx, "https://first.example/");
    browser.new_tab(cx, "https://second.example/");
    frames(&browser, cx, 4);
    browser.set_popover(cx, Some(Popover::Downloads));
    let before = browser.host.page_focus_asks().len();
    browser.activate_tab(cx, &first);
    frames(&browser, cx, 6);
    assert!(
        browser.host.page_focus_asks().split_off(before).is_empty(),
        "an open popover keeps the keyboard"
    );
    browser.set_popover(cx, None);
    frames(&browser, cx, 6);
    assert_eq!(
        browser.host.page_focus_asks().split_off(before),
        vec![first],
        "closing it hands the page the keyboard once"
    );
}

#[gpui::test]
fn a_popover_opened_again_right_away_still_owes_the_page_the_keyboard(cx: &mut TestAppContext) {
    for between in 0..4 {
        let browser = Browser::open_with(cx, |host| host.enable_viewless_page_slots());
        activate(cx, browser.handle.into());
        let first = browser.new_tab(cx, "https://first.example/");
        browser.new_tab(cx, "https://second.example/");
        frames(&browser, cx, 4);
        browser.set_popover(cx, Some(Popover::Downloads));
        browser.activate_tab(cx, &first);
        frames(&browser, cx, 6);
        browser.set_popover(cx, None);
        frames(&browser, cx, between);
        browser.set_popover(cx, Some(Popover::Downloads));
        frames(&browser, cx, 6);
        browser.set_popover(cx, None);
        frames(&browser, cx, 6);
        assert_eq!(
            browser.host.page_focus_asks().last(),
            Some(&first),
            "{between} frames in between"
        );
    }
}

#[derive(Clone, Copy, Debug)]
enum OpenMenu {
    Tab,
    BookmarksBar,
}

const MENUS: [OpenMenu; 2] = [OpenMenu::Tab, OpenMenu::BookmarksBar];

impl OpenMenu {
    fn open(self, browser: &Browser, cx: &mut TestAppContext) {
        match self {
            OpenMenu::Tab => open_tab_menu(browser, cx),
            OpenMenu::BookmarksBar => press(browser, cx, BOOKMARK, MouseButton::Right),
        }
        browser.redraw(cx);
        assert!(self.is_open(browser, cx), "{self:?} is open");
    }

    fn is_open(self, browser: &Browser, cx: &mut TestAppContext) -> bool {
        match self {
            OpenMenu::Tab => browser.view(cx, |view| view.ui().menu.is_some()),
            OpenMenu::BookmarksBar => browser.bounds(cx, MENU).is_some(),
        }
    }

    fn close(self, browser: &Browser, cx: &mut TestAppContext) {
        send(browser, cx, Msg::CloseOverlays);
        assert!(!self.is_open(browser, cx), "{self:?} is closed");
    }
}

#[derive(Clone, Copy, Debug)]
enum Closing {
    MenuFirst,
    PopoverFirst,
    MenuBeforeThePopoverOpens,
}

const CLOSINGS: [Closing; 3] = [
    Closing::MenuFirst,
    Closing::PopoverFirst,
    Closing::MenuBeforeThePopoverOpens,
];

#[gpui::test]
fn a_request_a_menu_held_back_outlives_the_downloads_panel(cx: &mut TestAppContext) {
    for menu in MENUS {
        for closing in CLOSINGS {
            let (browser, background, shown) = viewless_page_under_a_bar(cx);
            let before = browser.host.page_focus_asks().len();
            let asks = || browser.host.page_focus_asks().split_off(before);
            browser.activate_tab(cx, &shown);
            browser.redraw(cx);
            menu.open(&browser, cx);
            frames(&browser, cx, 4);
            browser
                .host
                .commit_document(browser.window.clone(), background);
            cx.run_until_parked();
            match closing {
                Closing::MenuFirst => {
                    browser.set_popover(cx, Some(Popover::Downloads));
                    frames(&browser, cx, 4);
                    menu.close(&browser, cx);
                }
                Closing::PopoverFirst => {
                    browser.set_popover(cx, Some(Popover::Downloads));
                    frames(&browser, cx, 4);
                    browser.set_popover(cx, None);
                }
                Closing::MenuBeforeThePopoverOpens => {
                    menu.close(&browser, cx);
                    browser.set_popover(cx, Some(Popover::Downloads));
                }
            }
            frames(&browser, cx, 6);
            assert!(
                asks().is_empty(),
                "{menu:?}, {closing:?}: whatever is still open keeps the keyboard: {:?}",
                asks()
            );
            match closing {
                Closing::PopoverFirst => menu.close(&browser, cx),
                _ => browser.set_popover(cx, None),
            }
            frames(&browser, cx, 8);
            assert_eq!(asks(), vec![shown], "{menu:?}, {closing:?}");
        }
    }
}

#[gpui::test]
fn a_page_switched_to_and_committed_under_a_menu_is_asked_once(cx: &mut TestAppContext) {
    let (browser, _, shown) = viewless_page_under_a_bar(cx);
    OpenMenu::Tab.open(&browser, cx);
    let before = browser.host.page_focus_asks().len();
    browser.activate_tab(cx, &shown);
    browser
        .host
        .commit_document(browser.window.clone(), shown.clone());
    cx.run_until_parked();
    browser.set_popover(cx, Some(Popover::Downloads));
    OpenMenu::Tab.close(&browser, cx);
    browser.set_popover(cx, None);
    frames(&browser, cx, 8);
    assert_eq!(
        browser.host.page_focus_asks().split_off(before),
        vec![shown]
    );
}
