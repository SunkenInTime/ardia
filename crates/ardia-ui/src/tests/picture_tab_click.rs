use std::sync::Arc;

use ardia_state::actions::{Action, PageUpdate, ProfilePatch};
use ardia_state::model::{PageKind, TabPin};
use ardia_state::settings::SettingsPatch;
use ardia_state::tabs::Tab;
use ardia_state::windows::WindowKind;
use ardia_state::{ProfileId, TabId, WindowId};
use gpui::{
    AppContext as _, Focusable as _, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, TestAppContext, point, px,
};

use super::support::{Browser, CLICK_REACH, tab_selector};
use crate::mock::HostCall;
use crate::msg::RenameTarget;

const HOME: &str = "https://home.example/";
const OTHER: &str = "https://other.example/";
const AWAY: &str = "https://home.example/reading";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Row,
    Tile,
    InFolder,
    Shared,
}

const KINDS: [Kind; 4] = [Kind::Row, Kind::Tile, Kind::InFolder, Kind::Shared];

struct Shown {
    browser: Browser,
    kind: Kind,
    page: TabId,
}

impl Shown {
    fn open(cx: &mut TestAppContext, kind: Kind) -> Shown {
        let browser = Browser::open(cx);
        browser.host.load_pinned_addresses();
        if kind == Kind::Shared {
            let patch = SettingsPatch::new().set("shareTabsAcrossWindows", true);
            browser.patch(cx, patch);
        }
        browser.new_tab(cx, OTHER);
        let page = browser.new_tab(cx, HOME);
        match kind {
            Kind::Row => browser.set_pin(cx, &page, Some(TabPin::Row)),
            Kind::Tile => browser.set_pin(cx, &page, Some(TabPin::TILE)),
            Kind::InFolder => browser.group_tabs(cx, vec![page.clone()], "Folder", true),
            Kind::Shared => {}
        }
        let shown = Shown {
            browser,
            kind,
            page,
        };
        shown.settle(cx);
        shown
    }

    fn settle(&self, cx: &mut TestAppContext) {
        self.browser.redraw(cx);
        self.browser.settle_rows(cx);
        self.browser.settle_tiles(cx);
        cx.executor().advance_clock(CLICK_REACH);
    }

    fn go_to(&self, cx: &mut TestAppContext, url: &str) {
        let update = PageUpdate {
            url: Some(url.into()),
            ..PageUpdate::default()
        };
        self.browser.update_page(cx, &self.page, update);
    }

    fn page_leaves_for_another_window(&self, cx: &mut TestAppContext) {
        let host = &self.browser.host;
        let url = Some("https://beside.example/");
        let there = host.open_window(WindowKind::Main, url).expect("a window");
        cx.run_until_parked();
        self.page_leaves_for(cx, &there);
    }

    fn share_top_apps(&self, cx: &mut TestAppContext, profile: &ProfileId, share: bool) {
        let update = Action::UpdateProfile {
            profile: profile.clone(),
            patch: ProfilePatch {
                share_top_apps: Some(share),
                ..ProfilePatch::default()
            },
        };
        self.browser.act(cx, update);
    }

    fn page_leaves_for_another_profile(&self, cx: &mut TestAppContext, both_profiles_here: bool) {
        self.browser.create_profile(cx, "Work", None);
        let state = self.browser.state();
        let personal = state.windows[&self.browser.window].profile_id.clone();
        let mut profiles = state.profile_order.iter();
        let work = profiles.find(|p| **p != personal).expect("Work").clone();
        self.browser.act(
            cx,
            Action::ShareProfileData {
                profile: work.clone(),
                with: personal.clone(),
            },
        );
        for profile in [&personal, &work] {
            self.share_top_apps(cx, profile, true);
        }
        if both_profiles_here {
            self.browser.switch_profile(cx, &work);
            self.browser.switch_profile(cx, &personal);
            self.browser.activate_tab(cx, &self.page);
        }
        let there = self.browser.host.open_window(WindowKind::Main, None);
        let window = there.expect("a window");
        let there = window.clone();
        let profile = work.clone();
        self.browser
            .act(cx, Action::SwitchProfile { window, profile });
        self.page_leaves_for(cx, &there);
        assert_eq!(self.browser.state().tabs[&self.page].profile_id, work);
        let state = self.browser.state();
        let here = state.windows[&self.browser.window].tab_ids.iter();
        let copies = here.filter(|t| state.tabs[*t].pin_key() == self.page.as_str());
        assert_eq!(copies.count(), 1 + usize::from(both_profiles_here));
    }

    fn page_leaves_for(&self, cx: &mut TestAppContext, there: &WindowId) {
        let host = &self.browser.host;
        let state = self.browser.state();
        let key = state.tabs[&self.page].pin_key().to_owned();
        let shown = state.windows[there].profile_id.clone();
        let mut tabs = state.tabs.values();
        let copy =
            tabs.find(|t| t.window_id == *there && t.pin_key() == key && t.profile_id == shown);
        let copy = copy.expect("the other window has the tab too").id.clone();
        self.browser.activate_tab(cx, &copy);
        self.settle(cx);
        assert_eq!(self.browser.state().tabs[&self.page].window_id, *there);
        assert!(self.shows_a_picture(), "{:?}: only a picture", self.kind);
        host.take_calls();
    }

    fn selected(&self) -> Arc<Tab> {
        Arc::clone(&self.browser.state().tabs[&self.browser.active()])
    }

    fn shows_a_picture(&self) -> bool {
        matches!(self.selected().page.kind, PageKind::Frozen { .. })
    }

    fn copy_here(&self) -> Arc<Tab> {
        let state = self.browser.state();
        let key = state.tabs[&self.page].pin_key();
        let mut tabs = state.tabs.values();
        let window = &self.browser.window;
        let shown = &state.windows[window].profile_id;
        let copy =
            tabs.find(|t| t.window_id == *window && t.pin_key() == key && t.profile_id == *shown);
        Arc::clone(copy.expect("this window has the tab"))
    }

    fn select_another_tab(&self, cx: &mut TestAppContext) {
        let state = self.browser.state();
        let mut tabs = state.tabs.values();
        let other = tabs.find(|t| t.window_id == self.browser.window && t.url == OTHER);
        let other = other.expect("another tab").id.clone();
        self.browser.activate_tab(cx, &other);
        self.settle(cx);
        assert_eq!(self.browser.active(), other, "{:?}", self.kind);
        assert!(!self.copy_here().page.has_page(), "{:?}", self.kind);
        self.browser.host.take_calls();
    }

    fn place(&self, cx: &mut TestAppContext) -> Point<Pixels> {
        let prefix = if self.kind == Kind::Tile {
            "tile"
        } else {
            "tab-row"
        };
        let selector = tab_selector(prefix, &self.copy_here().id);
        self.browser.drawn(cx, selector).center()
    }

    fn press(&self, cx: &mut TestAppContext, presses: usize) {
        let position = self.place(cx);
        let button = MouseButton::Left;
        let modifiers = Modifiers::none();
        for click_count in 1..=presses {
            let mut visual = self.browser.visual(cx);
            visual.simulate_event(MouseDownEvent {
                button,
                position,
                modifiers,
                click_count,
                first_mouse: false,
            });
            visual.simulate_event(MouseUpEvent {
                button,
                position,
                modifiers,
                click_count,
            });
            visual.run_until_parked();
            self.browser.redraw(cx);
        }
    }

    fn press_twice_before_a_redraw(&self, cx: &mut TestAppContext, between: impl FnOnce()) {
        let position = self.place(cx);
        let button = MouseButton::Left;
        let modifiers = Modifiers::none();
        let mut between = Some(between);
        cx.update_window(self.browser.handle.into(), |_, window, cx| {
            for click_count in [1, 2] {
                let down = MouseDownEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                    first_mouse: false,
                };
                let up = MouseUpEvent {
                    button,
                    position,
                    modifiers,
                    click_count,
                };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
                if click_count == 2
                    && let Some(between) = between.take()
                {
                    between();
                }
            }
        })
        .expect("the window is open");
        cx.run_until_parked();
        self.browser.redraw(cx);
    }

    fn assert_a_quick_double_click_worked(&self, cx: &mut TestAppContext, why: &str) {
        self.assert_page_is_here(&self.browser.window);
        if self.kind == Kind::Tile {
            assert_eq!(self.selected().url, HOME, "{why}");
            return;
        }
        let (renaming, typing) = self.browser.update(cx, |view, window, cx| {
            let typing = view.rename_input.focus_handle(cx).is_focused(window);
            (view.ui.rename.clone(), typing)
        });
        let page = RenameTarget::Tab(self.page.clone());
        assert_eq!((renaming, typing), (Some(page), true), "{why}");
        assert!(self.browser.bounds(cx, "rename-input").is_some(), "{why}");
    }

    fn reloads(&self) -> usize {
        let calls = self.browser.host.calls();
        let reloads = calls
            .iter()
            .filter(|c| matches!(c, HostCall::Reload { .. }));
        reloads.count()
    }

    fn assert_page_is_here(&self, window: &WindowId) {
        let why = format!("{:?}", self.kind);
        assert_eq!(self.browser.active(), self.page, "{why}: the page came");
        assert_eq!(self.selected().window_id, *window, "{why}");
        assert!(self.selected().page.has_page(), "{why}: it's live");
        assert_eq!(self.reloads(), 0, "{why}: and wasn't loaded again");
    }
}

#[gpui::test]
fn a_click_on_the_selected_tab_brings_its_page_from_another_window(cx: &mut TestAppContext) {
    for kind in KINDS {
        let shown = Shown::open(cx, kind);
        shown.go_to(cx, AWAY);
        shown.page_leaves_for_another_window(cx);
        let before = shown.browser.state().tabs[&shown.page].page.clone();
        shown.press(cx, 1);
        shown.assert_page_is_here(&shown.browser.window);
        let now = shown.selected();
        assert_eq!((now.url.as_str(), &now.page), (AWAY, &before), "{kind:?}");
    }
}

#[gpui::test]
fn a_click_on_the_selected_tab_changes_nothing_if_its_page_is_here(cx: &mut TestAppContext) {
    for kind in KINDS {
        let shown = Shown::open(cx, kind);
        let before = shown.browser.state();
        shown.browser.host.take_calls();
        shown.press(cx, 1);
        let after = shown.browser.state();
        assert!(Arc::ptr_eq(&before.tabs, &after.tabs), "{kind:?}");
        shown.assert_page_is_here(&shown.browser.window);
    }
}

#[gpui::test]
fn a_double_click_on_a_top_app_brings_its_page_without_reloading_it(cx: &mut TestAppContext) {
    let shown = Shown::open(cx, Kind::Tile);
    shown.page_leaves_for_another_window(cx);
    let before = shown.browser.state().tabs[&shown.page].page.clone();
    shown.press(cx, 2);
    shown.assert_page_is_here(&shown.browser.window);
    assert_eq!(shown.selected().url, HOME);
    assert_eq!(
        shown.selected().page,
        before,
        "the same page, not a new one"
    );
}

#[gpui::test]
fn a_double_click_on_a_top_app_with_its_page_here_still_reloads_it(cx: &mut TestAppContext) {
    let shown = Shown::open(cx, Kind::Tile);
    shown.browser.host.take_calls();
    shown.press(cx, 2);
    assert_eq!(shown.reloads(), 1);
}

#[gpui::test]
fn a_double_click_on_a_top_app_still_goes_to_its_pinned_address(cx: &mut TestAppContext) {
    for page_is_here in [true, false] {
        let shown = Shown::open(cx, Kind::Tile);
        shown.go_to(cx, AWAY);
        shown.settle(cx);
        if !page_is_here {
            shown.page_leaves_for_another_window(cx);
        }
        shown.press(cx, 2);
        shown.assert_page_is_here(&shown.browser.window);
        assert_eq!(shown.selected().url, HOME, "page here: {page_is_here}");
    }
}

#[gpui::test]
fn a_double_click_on_a_row_brings_its_page_and_still_renames(cx: &mut TestAppContext) {
    for kind in [Kind::Row, Kind::InFolder, Kind::Shared] {
        let shown = Shown::open(cx, kind);
        shown.page_leaves_for_another_window(cx);
        shown.press(cx, 2);
        shown.assert_page_is_here(&shown.browser.window);
        let renaming = shown.browser.view(cx, |view| view.ui.rename.clone());
        assert_eq!(renaming, Some(RenameTarget::Tab(shown.page)), "{kind:?}");
    }
}

#[gpui::test]
fn a_double_click_on_a_row_that_isnt_selected_brings_its_page_and_renames(cx: &mut TestAppContext) {
    for kind in [Kind::Row, Kind::InFolder, Kind::Shared] {
        let shown = Shown::open(cx, kind);
        shown.page_leaves_for_another_window(cx);
        shown.select_another_tab(cx);
        shown.press(cx, 2);
        shown.assert_page_is_here(&shown.browser.window);
        let renaming = shown.browser.view(cx, |view| view.ui.rename.clone());
        assert_eq!(renaming, Some(RenameTarget::Tab(shown.page)), "{kind:?}");
    }
}

#[gpui::test]
fn a_double_click_on_a_top_app_that_isnt_selected_ends_at_its_pinned_address(
    cx: &mut TestAppContext,
) {
    for left_from in [HOME, AWAY] {
        let shown = Shown::open(cx, Kind::Tile);
        shown.go_to(cx, left_from);
        shown.page_leaves_for_another_window(cx);
        shown.select_another_tab(cx);
        shown.press(cx, 2);
        shown.assert_page_is_here(&shown.browser.window);
        assert_eq!(shown.selected().url, HOME, "the page was on {left_from}");
    }
}

fn double_click_quickly(cx: &mut TestAppContext, page_moves_after_the_second_press: bool) {
    for kind in KINDS {
        for left_from in [HOME, AWAY] {
            for selected in [true, false] {
                let why = format!("{kind:?}, page on {left_from}, selected here: {selected}");
                let shown = Shown::open(cx, kind);
                shown.go_to(cx, left_from);
                shown.page_leaves_for_another_window(cx);
                if !selected {
                    shown.select_another_tab(cx);
                }
                let host = Arc::clone(&shown.browser.host);
                if page_moves_after_the_second_press {
                    host.hold_activation();
                }
                shown.press_twice_before_a_redraw(cx, || {
                    if page_moves_after_the_second_press {
                        host.release_activation();
                    }
                });
                shown.assert_a_quick_double_click_worked(cx, &why);
            }
        }
    }
}

#[gpui::test]
fn a_double_click_works_if_the_sidebar_hasnt_redrawn_in_between(cx: &mut TestAppContext) {
    double_click_quickly(cx, false);
}

#[gpui::test]
fn a_double_click_works_if_the_page_moves_after_its_second_press(cx: &mut TestAppContext) {
    double_click_quickly(cx, true);
}

#[gpui::test]
fn a_double_click_works_if_the_page_was_in_another_profile_that_shares_its_top_apps(
    cx: &mut TestAppContext,
) {
    for moves_after_the_second_press in [false, true] {
        for both_profiles_here in [false, true] {
            for left_from in [HOME, AWAY] {
                for selected in [true, false] {
                    let why = format!(
                        "page moves after the second press: {moves_after_the_second_press}, \
                         both profiles here: {both_profiles_here}, on {left_from}, \
                         selected here: {selected}"
                    );
                    let shown = Shown::open(cx, Kind::Tile);
                    shown.go_to(cx, left_from);
                    shown.page_leaves_for_another_profile(cx, both_profiles_here);
                    if !selected {
                        shown.select_another_tab(cx);
                    }
                    let host = Arc::clone(&shown.browser.host);
                    if moves_after_the_second_press {
                        host.hold_activation();
                    }
                    shown.press_twice_before_a_redraw(cx, || {
                        if moves_after_the_second_press {
                            host.release_activation();
                        }
                    });
                    shown.assert_a_quick_double_click_worked(cx, &why);
                }
            }
        }
    }
}

#[gpui::test]
fn a_tab_someone_moved_to_another_window_isnt_mixed_up_with_one_here(cx: &mut TestAppContext) {
    let shown = Shown::open(cx, Kind::Row);
    let twin = shown.browser.new_tab(cx, HOME);
    let moved = shown.browser.new_tab(cx, HOME);
    let there = shown.browser.host.open_window(WindowKind::Main, None);
    let window = there.expect("a window");
    cx.run_until_parked();
    let tab = moved.clone();
    let index = 0;
    shown
        .browser
        .act(cx, Action::MoveTab { tab, window, index });
    let own_copy = |tab: &TabId, cx: &mut TestAppContext| {
        shown.browser.view(cx, |view| view.own_copy(tab.clone()))
    };
    assert_ne!(
        shown.browser.state().tabs[&moved].window_id,
        shown.browser.window
    );
    for tab in [&moved, &twin, &shown.page] {
        assert_eq!(own_copy(tab, cx), *tab);
    }
}

#[gpui::test]
fn a_selected_tab_with_only_a_picture_can_still_be_dragged(cx: &mut TestAppContext) {
    for kind in KINDS {
        let shown = Shown::open(cx, kind);
        shown.page_leaves_for_another_window(cx);
        let at = shown.place(cx);
        let mut visual = shown.browser.visual(cx);
        let button = MouseButton::Left;
        visual.simulate_mouse_down(at, button, Modifiers::none());
        visual.run_until_parked();
        for step in [6., 12., 18.] {
            visual.simulate_mouse_move(at + point(px(0.), px(step)), button, Modifiers::none());
            visual.run_until_parked();
        }
        let dragged = crate::sidebar::drag::live_drag(shown.browser.window.as_str());
        assert_eq!(dragged, Some(shown.browser.active()), "{kind:?}");
        assert!(shown.shows_a_picture(), "{kind:?}: the page stays there");
        visual.simulate_mouse_up(at, button, Modifiers::none());
        visual.run_until_parked();
    }
}

#[gpui::test]
fn copies_in_profiles_that_dont_share_top_apps_arent_mixed_up(cx: &mut TestAppContext) {
    for both_profiles_here in [false, true] {
        let shown = Shown::open(cx, Kind::Tile);
        shown.page_leaves_for_another_profile(cx, both_profiles_here);
        let here = shown.copy_here();
        let own_copy = |tab: &TabId, cx: &mut TestAppContext| {
            let tab = tab.clone();
            shown.browser.view(cx, |view| view.own_copy(tab))
        };
        assert_eq!(own_copy(&shown.page, cx), here.id, "shared");
        for profile in shown.browser.state().profile_order.iter() {
            shown.share_top_apps(cx, profile, false);
        }
        let state = shown.browser.state();
        let (there, here) = (&state.tabs[&shown.page], &state.tabs[&here.id]);
        assert_ne!(there.window_id, here.window_id);
        assert_ne!(there.profile_id, here.profile_id);
        assert_eq!(there.pin_key(), here.pin_key());
        assert_ne!(own_copy(&shown.page, cx), here.id, "not shared");
    }
}
