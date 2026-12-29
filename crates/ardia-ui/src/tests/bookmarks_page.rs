use ardia_state::BookmarkId;
use ardia_state::bookmarks::BookmarkNode;
use gpui::TestAppContext;

use super::support::{Browser, active_profile as profile, bar_titles};
use crate::UiHost;
use crate::pages::bookmarks::edits;

fn seed(browser: &Browser) -> (BookmarkId, Vec<BookmarkId>) {
    let profile = profile(browser);
    let store = browser.host.store();
    let mut made = Vec::new();
    for name in ["Alpha", "Beta", "Gamma"] {
        made.push(
            edits::add_url_to_bar(
                store,
                &profile,
                name,
                &format!("https://{}.example/", name.to_lowercase()),
            )
            .unwrap(),
        );
    }
    let folder = edits::add_folder_to_bar(store, &profile, "Work").unwrap();
    (folder, made)
}

fn click(browser: &Browser, cx: &mut TestAppContext, selector: &'static str) {
    browser.click(cx, selector);
}

#[gpui::test]
fn the_bookmarks_page_lists_the_bar_beside_the_folder_tree(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    assert!(browser.bounds(cx, "bookmarks-page").is_some());
    let tree = browser.drawn(cx, "bookmarks-tree");
    let list = browser.drawn(cx, "bookmarks-list");
    assert!(tree.right() <= list.left(), "the tree sits beside the list");
    assert!(browser.bounds(cx, "bookmark-row:Alpha").is_some());
    assert!(browser.bounds(cx, "bookmark-row:Work").is_some());
}

#[gpui::test]
fn more_actions_has_matching_outer_insets(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    browser.click(cx, "bookmark-row:Alpha");
    let row = browser.drawn(cx, "bookmark-row:Alpha");
    let button = browser.drawn(cx, "bookmark-more-0");
    let inset = button.top() - row.top();
    assert_eq!(row.bottom() - button.bottom(), inset);
    assert_eq!(row.right() - button.right(), inset);
}

#[gpui::test]
fn selection_actions_stay_in_the_header_when_the_page_narrows(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    browser.click(cx, "bookmark-row:Alpha");
    for width in [785., 675., 1180.] {
        browser
            .visual(cx)
            .simulate_resize(gpui::size(gpui::px(width), gpui::px(650.)));
        browser.redraw(cx);
        let page = browser.drawn(cx, "bookmarks-page");
        let list = browser.drawn(cx, "bookmarks-list");
        let search = browser.drawn(cx, "page-search");
        let cancel = browser.drawn(cx, "bookmarks-cancel-selection");
        let delete = browser.drawn(cx, "bookmarks-delete");
        assert!(cancel.right() <= delete.left());
        assert!(delete.right() <= page.right() && delete.bottom() <= list.top());
        assert!(search.right() <= cancel.left() || search.bottom() <= cancel.top());
        if width >= 785. {
            assert!(search.top() < delete.bottom() && delete.top() < search.bottom());
        }
    }
    browser.click(cx, "bookmarks-cancel-selection");
    assert!(browser.bounds(cx, "bookmarks-delete").is_none());
}

#[gpui::test]
fn cancel_clears_the_bookmark_range_before_the_next_shift_click(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    browser.click(cx, "bookmark-row:Alpha");
    browser.click_with(cx, "bookmark-row:Beta", gpui::Modifiers::shift());
    browser.click(cx, "bookmarks-cancel-selection");
    assert!(browser.bounds(cx, "bookmarks-delete").is_none());
    assert!(browser.bounds(cx, "bookmarks-organize").is_some());
    browser.click_with(cx, "bookmark-row:Gamma", gpui::Modifiers::shift());
    browser.click(cx, "bookmarks-delete");
    assert_eq!(bar_titles(&browser), ["Alpha", "Beta", "Work"]);
    browser.click(cx, "bookmarks-undo-action");
    assert_eq!(bar_titles(&browser), ["Alpha", "Beta", "Gamma", "Work"]);
}

#[gpui::test]
fn deleting_a_row_offers_undo(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    click(&browser, cx, "bookmark-row:Alpha");
    browser.keys(cx, "backspace");
    assert_eq!(bar_titles(&browser), ["Beta", "Gamma", "Work"]);
    assert!(browser.bounds(cx, "bookmarks-undo").is_some());
    super::toast_frames::assert_message(
        &browser,
        cx,
        "1 item deleted",
        gpui::accesskit::Role::Status,
        gpui::accesskit::Live::Polite,
    );
    browser.click(cx, "bookmarks-undo-action");
    assert_eq!(bar_titles(&browser), ["Alpha", "Beta", "Gamma", "Work"]);
}

#[gpui::test]
fn the_organize_menu_makes_a_new_folder(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    click(&browser, cx, "bookmarks-organize");
    assert!(browser.bounds(cx, "bookmark-menu").is_some());
    click(&browser, cx, "bookmark-menu:New Folder…");
    assert!(browser.bounds(cx, "bookmark-dialog").is_some());
    assert!(browser.bounds(cx, "bookmark-folder-picker").is_some());
    browser.typed(cx, "Reading");
    browser.keys(cx, "enter");
    assert!(browser.bounds(cx, "bookmark-dialog").is_none());
    assert!(bar_titles(&browser).contains(&"Reading".to_owned()));
    let state = browser.state();
    let tree = state.bookmarks_of(&profile(&browser)).unwrap();
    let made =
        tree.children(tree.bar().as_str())
            .iter()
            .find_map(|id| match tree.get(id.as_str()) {
                Some(BookmarkNode::Folder { title, .. }) if title == "Reading" => Some(id.clone()),
                _ => None,
            });
    assert!(made.is_some());
}

#[gpui::test]
fn row_menus_edit_bookmarks(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    let row = browser.bounds(cx, "bookmark-row:Alpha").unwrap();
    let mut visual = browser.visual(cx);
    visual.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Right,
        position: row.center(),
        modifiers: gpui::Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    visual.run_until_parked();
    assert!(
        browser
            .bounds(cx, "bookmark-menu:Open in New Tab")
            .is_some()
    );
    assert!(browser.bounds(cx, "bookmark-menu:Edit…").is_some());
    click(&browser, cx, "bookmark-menu:Edit…");
    assert!(browser.bounds(cx, "bookmark-dialog").is_some());
    browser.keys(cx, "cmd-a");
    browser.typed(cx, "Renamed");
    browser.keys(cx, "enter");
    assert_eq!(bar_titles(&browser)[0], "Renamed");
}

fn drag(
    browser: &Browser,
    cx: &mut TestAppContext,
    from: gpui::Point<gpui::Pixels>,
    to: gpui::Point<gpui::Pixels>,
) {
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_down(from, gpui::MouseButton::Left, gpui::Modifiers::none());
    for step in 1..=6 {
        let t = step as f32 / 6.0;
        let at = gpui::point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
        visual.simulate_mouse_move(at, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    }
    visual.simulate_mouse_up(to, gpui::MouseButton::Left, gpui::Modifiers::none());
    visual.run_until_parked();
}

#[gpui::test]
fn dragging_moves_rows_into_folders_and_between_rows(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let (folder, _) = seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    let alpha = browser.bounds(cx, "bookmark-row:Alpha").unwrap();
    let work = browser.bounds(cx, "bookmark-row:Work").unwrap();
    drag(&browser, cx, alpha.center(), work.center());
    assert_eq!(bar_titles(&browser), ["Beta", "Gamma", "Work"]);
    let state = browser.state();
    let tree = state.bookmarks_of(&profile(&browser)).unwrap();
    assert_eq!(tree.children(folder.as_str()).len(), 1);
    let gamma = browser.bounds(cx, "bookmark-row:Gamma").unwrap();
    let beta = browser.bounds(cx, "bookmark-row:Beta").unwrap();
    drag(
        &browser,
        cx,
        gamma.center(),
        gpui::point(beta.center().x, beta.top() + gpui::px(4.)),
    );
    assert_eq!(bar_titles(&browser), ["Gamma", "Beta", "Work"]);
    let gamma = browser.bounds(cx, "bookmark-row:Gamma").unwrap();
    let beta = browser.bounds(cx, "bookmark-row:Beta").unwrap();
    let work = browser.bounds(cx, "bookmark-row:Work").unwrap();
    let mut visual = browser.visual(cx);
    visual.simulate_mouse_down(
        beta.center(),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    for at in [
        beta.center() + gpui::point(gpui::px(0.), gpui::px(8.)),
        work.center(),
    ] {
        visual.simulate_mouse_move(at, Some(gpui::MouseButton::Left), gpui::Modifiers::none());
    }
    visual.simulate_mouse_up(
        gpui::point(gamma.center().x, gamma.top() + gpui::px(4.)),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    visual.run_until_parked();
    assert_eq!(
        bar_titles(&browser),
        ["Beta", "Gamma", "Work"],
        "a release lands on the row under the pointer, not the last move's aim"
    );
}

#[gpui::test]
fn the_open_folder_is_marked_like_a_selected_row_not_with_the_accent(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    browser.redraw(cx);
    let bounds = browser
        .bounds(cx, "bookmarks-folder:Bookmarks Bar")
        .expect("the open folder's row");
    let visual = gpui::VisualTestContext::from_window(browser.handle.into(), cx);
    visual.run_until_parked();
    let (quads, scale) = browser
        .handle
        .update(cx, |_, window, _| {
            (window.painted_quads(), window.scale_factor())
        })
        .expect("open");
    let near = |a: gpui::ScaledPixels, b: gpui::Pixels| (a.0 / scale - f32::from(b)).abs() < 0.75;
    let shown = quads
        .iter()
        .filter(|quad| {
            near(quad.bounds.origin.x, bounds.origin.x)
                && near(quad.bounds.origin.y, bounds.origin.y)
                && near(quad.bounds.size.width, bounds.size.width)
                && near(quad.bounds.size.height, bounds.size.height)
        })
        .find_map(|quad| quad.background.as_solid().filter(|fill| fill.a > 0.001))
        .expect("the open folder paints a fill");
    let (selected, accent) = browser.view(cx, |view| {
        (view.look().p.row_selected, view.look().p.form_accent)
    });
    assert_eq!(shown, selected);
    assert_ne!(shown, accent);
}

#[gpui::test]
fn the_row_last_picked_is_the_one_a_screen_reader_is_on(cx: &mut TestAppContext) {
    use super::support::a11y_focus;
    use gpui::accesskit::Role;
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    click(&browser, cx, "bookmark-row:Alpha");
    let option = |title: &str| (Role::ListBoxOption, title.to_owned());
    assert_eq!(a11y_focus(&browser, cx), option("Alpha"));
    browser.click_with(
        cx,
        "bookmark-row:Gamma",
        gpui::Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    assert_eq!(a11y_focus(&browser, cx), option("Gamma"));
    click(&browser, cx, "bookmarks-cancel-selection");
    assert_ne!(a11y_focus(&browser, cx).0, Role::ListBoxOption);
}

#[gpui::test]
fn select_all_moves_a_screen_reader_off_a_row_that_was_dragged_away(cx: &mut TestAppContext) {
    use super::support::a11y_focus;
    use gpui::accesskit::Role;
    let browser = Browser::open(cx);
    seed(&browser);
    browser.new_tab(cx, "ardia://bookmarks");
    click(&browser, cx, "bookmark-row:Alpha");
    let alpha = browser.drawn(cx, "bookmark-row:Alpha");
    let work = browser.drawn(cx, "bookmark-row:Work");
    drag(&browser, cx, alpha.center(), work.center());
    assert_eq!(bar_titles(&browser), ["Beta", "Gamma", "Work"]);
    browser.keys(cx, "cmd-a");
    let option = |title: &str| (Role::ListBoxOption, title.to_owned());
    assert_eq!(a11y_focus(&browser, cx), option("Beta"));
}

#[gpui::test]
fn a_picked_row_scrolled_far_away_offers_no_unseen_button(cx: &mut TestAppContext) {
    use super::support::a11y_focus;
    use gpui::accesskit::Role;
    let browser = Browser::open(cx);
    let profile = profile(&browser);
    for n in 0..200 {
        let (name, url) = (format!("Page {n}"), format!("https://page-{n}.example/"));
        edits::add_url_to_bar(browser.host.store(), &profile, &name, &url).unwrap();
    }
    browser.new_tab(cx, "ardia://bookmarks");
    click(&browser, cx, "bookmark-row:Page 0");
    let picked = (Role::ListBoxOption, "Page 0".to_owned());
    let buttons_reached = |cx: &mut TestAppContext, back: bool| {
        let mut reached = 0;
        for _ in 0..80 {
            browser.update(cx, |_, window, cx| {
                if back {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            });
            reached += usize::from(a11y_focus(&browser, cx).1 == "More actions");
        }
        reached
    };
    assert_eq!(a11y_focus(&browser, cx), picked);
    assert_ne!(buttons_reached(cx, false), 0);
    assert_ne!(buttons_reached(cx, true), 0);
    click(&browser, cx, "bookmark-row:Page 0");
    let list = browser.drawn(cx, "bookmarks-list");
    browser.visual(cx).simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-4000.))),
        ..Default::default()
    });
    browser.visual(cx).simulate_mouse_move(
        gpui::point(gpui::px(1.), gpui::px(1.)),
        None,
        gpui::Modifiers::default(),
    );
    assert_eq!(a11y_focus(&browser, cx), picked);
    assert_eq!(buttons_reached(cx, false), 0);
    assert_eq!(buttons_reached(cx, true), 0);
}
