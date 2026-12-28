use std::sync::Arc;

use ardia_state::Action;
use ardia_state::settings::SettingsPatch;
use ardia_state::shortcuts::Shortcut as Keys;
use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext, WindowHandle, px, size};

use super::support::open_settings;
use crate::host::{NativeMenuItem, UiHost};
use crate::mock::MockUiHost;
use crate::platform_copy::{PLATFORM, Platform};
use crate::settings::SettingsWindowView;

type Opened = (Arc<MockUiHost>, WindowHandle<SettingsWindowView>);

fn opened(cx: &mut TestAppContext, width: f32, height: f32) -> Opened {
    let (host, handle) = open_settings(cx);
    visual(cx, handle).simulate_resize(size(px(width), px(height)));
    cx.run_until_parked();
    (host, handle)
}

fn visual(cx: &mut TestAppContext, handle: WindowHandle<SettingsWindowView>) -> VisualTestContext {
    let visual = VisualTestContext::from_window(handle.into(), cx);
    visual.run_until_parked();
    visual
}

fn bounds(
    cx: &mut TestAppContext,
    handle: WindowHandle<SettingsWindowView>,
    selector: &'static str,
) -> Bounds<Pixels> {
    visual(cx, handle)
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} shows"))
}

fn set(host: &MockUiHost, cx: &mut TestAppContext, key: &str, value: serde_json::Value) {
    host.store()
        .dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set(key, value),
            from_sync: false,
        })
        .expect("the setting saves");
    cx.run_until_parked();
}

fn open_menu(
    cx: &mut TestAppContext,
    handle: WindowHandle<SettingsWindowView>,
    row: &'static str,
    trigger: &'static str,
) -> Bounds<Pixels> {
    handle
        .update(cx, |view, _, cx| view.reveal(row, cx))
        .expect("open");
    let trigger = bounds(cx, handle, trigger);
    let mut visual = visual(cx, handle);
    visual.simulate_click(trigger.center(), Modifiers::none());
    visual.run_until_parked();
    trigger
}

fn text_width(
    cx: &mut TestAppContext,
    handle: WindowHandle<SettingsWindowView>,
    text: &str,
) -> Pixels {
    let text = text.to_owned();
    handle
        .update(cx, |_, window, _| {
            let run = window.text_style().to_run(text.len());
            let size = px(crate::primitives::tokens::type_size::body());
            window
                .text_system()
                .shape_line(text.into(), size, &[run], None)
                .width
        })
        .expect("open")
}

#[gpui::test]
fn a_settings_menu_is_as_wide_as_its_widest_row(cx: &mut TestAppContext) {
    let (_host, handle) = opened(cx, 900., 660.);
    let trigger = open_menu(
        cx,
        handle,
        "general.windowsAndTabs",
        "popup:general.windowsAndTabs",
    );
    let menu = bounds(cx, handle, "popup-menu:general.windowsAndTabs");
    assert!(menu.size.width >= trigger.size.width);
    assert!((menu.right() - trigger.right()).abs() < px(1.));
    let needed = text_width(cx, handle, "Keep windows and tabs");
    let title = bounds(cx, handle, "popup-item:general.windowsAndTabs:0:title");
    assert!(title.size.width >= needed, "{title:?} needs {needed:?}");
}

#[gpui::test]
fn a_settings_menu_puts_its_check_on_the_right_without_shifting_labels(cx: &mut TestAppContext) {
    let (_host, handle) = opened(cx, 900., 660.);
    open_menu(
        cx,
        handle,
        "general.windowsAndTabs",
        "popup:general.windowsAndTabs",
    );
    let menu_before = bounds(cx, handle, "popup-menu:general.windowsAndTabs");
    let title0 = bounds(cx, handle, "popup-item:general.windowsAndTabs:0:title");
    let title1 = bounds(cx, handle, "popup-item:general.windowsAndTabs:1:title");
    let title2 = bounds(cx, handle, "popup-item:general.windowsAndTabs:2:title");
    let check0 = bounds(cx, handle, "popup-item:general.windowsAndTabs:0:check");
    assert!(
        check0.left() >= title0.right(),
        "check {check0:?} should sit to the right of title {title0:?}"
    );
    assert!(
        (title0.left() - title1.left()).abs() < px(0.5)
            && (title0.left() - title2.left()).abs() < px(0.5),
        "titles should align: {title0:?}, {title1:?}, {title2:?}"
    );

    let item1 = bounds(cx, handle, "popup-item:general.windowsAndTabs:1");
    let mut view = visual(cx, handle);
    view.simulate_click(item1.center(), Modifiers::none());
    view.run_until_parked();
    open_menu(
        cx,
        handle,
        "general.windowsAndTabs",
        "popup:general.windowsAndTabs",
    );

    let menu_after = bounds(cx, handle, "popup-menu:general.windowsAndTabs");
    let title0_after = bounds(cx, handle, "popup-item:general.windowsAndTabs:0:title");
    let title1_after = bounds(cx, handle, "popup-item:general.windowsAndTabs:1:title");
    let check1 = bounds(cx, handle, "popup-item:general.windowsAndTabs:1:check");
    assert!(
        check1.left() >= title1_after.right(),
        "check {check1:?} should sit to the right of title {title1_after:?}"
    );
    assert!(
        (title0_after.left() - title0.left()).abs() < px(0.5)
            && (title1_after.left() - title1.left()).abs() < px(0.5),
        "labels should not shift when selection changes"
    );
    assert!(
        (menu_after.size.width - menu_before.size.width).abs() < px(0.5),
        "menu width should not shift: {menu_before:?} vs {menu_after:?}"
    );
}

fn inside_the_pane(
    cx: &mut TestAppContext,
    handle: WindowHandle<SettingsWindowView>,
    selector: &'static str,
) -> Bounds<Pixels> {
    let pane = bounds(cx, handle, "settings-card");
    let menu = bounds(cx, handle, selector);
    assert!(
        menu.left() >= pane.left() && menu.right() <= pane.right(),
        "{menu:?} in {pane:?}"
    );
    menu
}

fn long_engine(host: &MockUiHost, cx: &mut TestAppContext) {
    set(
        host,
        cx,
        "customSearchEngines",
        serde_json::json!([{"id": "long", "keyword": "long", "name": "Long name ".repeat(40), "url": "https://long.test/?q=%s"}]),
    );
}

#[gpui::test]
fn a_settings_menu_stays_in_its_pane_when_a_row_is_very_long(cx: &mut TestAppContext) {
    for (width, long) in [(720., false), (720., true), (1400., false), (1400., true)] {
        let (host, handle) = opened(cx, width, 660.);
        if long {
            long_engine(&host, cx);
        }
        let trigger = open_menu(
            cx,
            handle,
            "general.searchEngine",
            "popup:general.searchEngine",
        );
        let menu = inside_the_pane(cx, handle, "popup-menu:general.searchEngine");
        let past = menu.right() - trigger.right();
        if long {
            assert!(menu.size.width > trigger.size.width, "{menu:?}");
            assert!(past > px(-1.), "{menu:?}");
        } else {
            assert!(past.abs() < px(1.), "{menu:?}");
        }
    }
}

#[gpui::test]
fn an_open_settings_menu_stays_in_its_pane_when_the_window_narrows(cx: &mut TestAppContext) {
    let (host, handle) = opened(cx, 1400., 660.);
    long_engine(&host, cx);
    open_menu(
        cx,
        handle,
        "general.searchEngine",
        "popup:general.searchEngine",
    );
    for width in [1000., 720.] {
        visual(cx, handle).simulate_resize(size(px(width), px(660.)));
        cx.run_until_parked();
        inside_the_pane(cx, handle, "popup-menu:general.searchEngine");
        handle.update(cx, |_, _, cx| cx.notify()).expect("open");
        cx.run_until_parked();
        inside_the_pane(cx, handle, "popup-menu:general.searchEngine");
    }
}

#[gpui::test]
fn a_menu_opened_from_the_left_of_the_pane_moves_right_instead_of_covering_the_sidebar(
    cx: &mut TestAppContext,
) {
    let widths = [("Row", 1), ("Long name ", 4), ("Long name ", 40)].map(|(label, count)| {
        let (host, handle) = opened(cx, 720., 660.);
        let pane = bounds(cx, handle, "settings-card");
        let trigger = Bounds::new(
            gpui::point(pane.left() + px(20.), px(100.)),
            size(px(60.), px(24.)),
        );
        handle
            .update(cx, |view, window, cx| {
                let p = view.look.p;
                let popup = view.popup.clone();
                let item = NativeMenuItem {
                    id: "row".into(),
                    title: label.repeat(count),
                    enabled: true,
                    ..Default::default()
                };
                let items = crate::settings::fitted_menu::PopupItems {
                    items: vec![item],
                    verbatim: true,
                };
                drop(crate::settings::fitted_menu::Popup::show(
                    &popup, &*host, items, trigger, p, window, cx,
                ));
            })
            .expect("open");
        cx.run_until_parked();
        let menu = inside_the_pane(cx, handle, "fitted-popup");
        assert!(menu.size.width >= px(256.), "{menu:?}");
        menu.size.width
    });
    assert!(widths.is_sorted_by(|a, b| a < b), "{widths:?}");
}

fn many_engines(host: &MockUiHost, cx: &mut TestAppContext) -> usize {
    let engines: Vec<_> = (0..20)
        .map(|n| {
            serde_json::json!({
                "id": format!("engine{n}"),
                "keyword": format!("engine{n}"),
                "name": format!("Engine {n}"),
                "url": format!("https://engine{n}.test/?q=%s"),
            })
        })
        .collect();
    set(host, cx, "customSearchEngines", engines.into());
    let state = host.store().snapshot();
    let listed = state.search_engines(&state.last_active_profile());
    assert!(listed.len() > 20, "{} engines", listed.len());
    let last = listed.last().expect("an engine").id.clone();
    set(host, cx, "searchEngine", last.into());
    listed.len() - 1
}

#[gpui::test]
fn a_settings_menu_opens_with_the_ticked_row_in_view(cx: &mut TestAppContext) {
    let (host, handle) = opened(cx, 900., 200.);
    let last = many_engines(&host, cx);
    for _ in 0..2 {
        open_menu(
            cx,
            handle,
            "general.searchEngine",
            "popup:general.searchEngine",
        );
        assert!(shows_whole(cx, handle, last));
        cx.simulate_keystrokes(handle.into(), "home escape");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_menu_list_scrolled_by_hand_keeps_its_place_when_drawn_again(cx: &mut TestAppContext) {
    let (host, handle) = opened(cx, 900., 200.);
    many_engines(&host, cx);
    open_menu(
        cx,
        handle,
        "general.searchEngine",
        "popup:general.searchEngine",
    );
    let menu = bounds(cx, handle, "popup-menu:general.searchEngine");
    let before = bounds(cx, handle, "popup-item:general.searchEngine:0");
    visual(cx, handle).simulate_event(gpui::ScrollEvent {
        position: menu.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(120.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let scrolled = bounds(cx, handle, "popup-item:general.searchEngine:0");
    assert!(
        scrolled.top() > before.top(),
        "{before:?} then {scrolled:?}"
    );
    for _ in 0..2 {
        handle.update(cx, |_, _, cx| cx.notify()).expect("open");
        cx.run_until_parked();
        assert_eq!(
            bounds(cx, handle, "popup-item:general.searchEngine:0"),
            scrolled
        );
    }
}

const ENGINES: &str = "popup-menu:general.searchEngine";

fn engine_row(index: usize) -> &'static str {
    Box::leak(format!("popup-item:general.searchEngine:{index}").into_boxed_str())
}

fn open_engines(cx: &mut TestAppContext, height: f32) -> (WindowHandle<SettingsWindowView>, usize) {
    let (host, handle) = opened(cx, 900., height);
    let last = many_engines(&host, cx);
    open_menu(
        cx,
        handle,
        "general.searchEngine",
        "popup:general.searchEngine",
    );
    (handle, last)
}

fn resize(cx: &mut TestAppContext, handle: WindowHandle<SettingsWindowView>, height: f32) {
    visual(cx, handle).simulate_resize(size(px(900.), px(height)));
    cx.run_until_parked();
}

fn scroll_list(cx: &mut TestAppContext, handle: WindowHandle<SettingsWindowView>, by: Pixels) {
    let position = bounds(cx, handle, ENGINES).center();
    scroll_at(cx, handle, position, by);
}

fn scroll_at(
    cx: &mut TestAppContext,
    handle: WindowHandle<SettingsWindowView>,
    position: gpui::Point<Pixels>,
    by: Pixels,
) {
    visual(cx, handle).simulate_event(gpui::ScrollEvent {
        position,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), by)),
        ..Default::default()
    });
    cx.run_until_parked();
}

fn shows_whole(
    cx: &mut TestAppContext,
    handle: WindowHandle<SettingsWindowView>,
    index: usize,
) -> bool {
    let list = handle
        .update(cx, |view, _, _| view.menu_scroll.rows.bounds())
        .expect("open");
    let row = bounds(cx, handle, engine_row(index));
    row.top() >= list.top() && row.bottom() <= list.bottom()
}

fn list_offset(cx: &mut TestAppContext, handle: WindowHandle<SettingsWindowView>) -> Pixels {
    handle
        .update(cx, |view, _, _| view.menu_scroll.rows.offset().y)
        .expect("open")
}

#[gpui::test]
fn the_ticked_row_stays_in_view_when_the_window_gets_less_tall_and_taller(cx: &mut TestAppContext) {
    let (handle, last) = open_engines(cx, 1200.);
    assert!(shows_whole(cx, handle, last));
    for height in [480., 1200., 700., 480.] {
        resize(cx, handle, height);
        assert!(shows_whole(cx, handle, last), "at {height}");
        assert!(height > 480. || !shows_whole(cx, handle, 0));
    }
}

#[gpui::test]
fn the_ticked_row_stays_in_view_while_the_window_shrinks_a_pixel_at_a_time(
    cx: &mut TestAppContext,
) {
    let (handle, last) = open_engines(cx, 520.);
    for height in (440..520).rev() {
        resize(cx, handle, height as f32);
        assert!(shows_whole(cx, handle, last), "at {height}");
    }
    assert!(!shows_whole(cx, handle, 0));
}

#[gpui::test]
fn the_highlighted_row_stays_in_view_when_the_window_gets_less_tall(cx: &mut TestAppContext) {
    let (handle, last) = open_engines(cx, 1200.);
    cx.simulate_keystrokes(handle.into(), "home");
    cx.run_until_parked();
    resize(cx, handle, 480.);
    assert!(shows_whole(cx, handle, 0));
    assert!(!shows_whole(cx, handle, last));
    resize(cx, handle, 1200.);
    cx.simulate_keystrokes(handle.into(), "end up up");
    cx.run_until_parked();
    resize(cx, handle, 480.);
    assert!(shows_whole(cx, handle, last - 2));
}

#[gpui::test]
fn a_list_scrolled_away_from_its_ticked_row_keeps_its_place_when_the_window_changes(
    cx: &mut TestAppContext,
) {
    let (handle, last) = open_engines(cx, 480.);
    scroll_list(cx, handle, px(5000.));
    scroll_list(cx, handle, px(-40.));
    let place = list_offset(cx, handle);
    assert_eq!(place, px(-40.));
    for height in [440., 500., 440.] {
        resize(cx, handle, height);
        assert_eq!(list_offset(cx, handle), place, "at {height}");
        assert!(!shows_whole(cx, handle, last));
    }
}

#[gpui::test]
fn a_ticked_row_scrolled_half_out_stays_there_when_the_window_changes(cx: &mut TestAppContext) {
    let (handle, last) = open_engines(cx, 480.);
    let row = bounds(cx, handle, engine_row(last));
    scroll_list(cx, handle, row.size.height / 2.);
    let place = list_offset(cx, handle);
    assert!(!shows_whole(cx, handle, last));
    handle.update(cx, |_, _, cx| cx.notify()).expect("open");
    cx.run_until_parked();
    assert_eq!(list_offset(cx, handle), place);
    resize(cx, handle, 440.);
    assert_eq!(list_offset(cx, handle), place);
}

#[gpui::test]
fn a_list_scrolled_by_hand_keeps_its_place_however_slowly_the_window_grows(
    cx: &mut TestAppContext,
) {
    for heights in [&[491.][..], &[490., 491.]] {
        let (handle, last) = open_engines(cx, 480.);
        scroll_list(cx, handle, px(34.));
        let place = list_offset(cx, handle);
        assert!(!shows_whole(cx, handle, last));
        for height in heights {
            resize(cx, handle, *height);
            assert_eq!(list_offset(cx, handle), place, "at {height} of {heights:?}");
        }
        scroll_list(cx, handle, px(-5000.));
        resize(cx, handle, 440.);
        assert!(shows_whole(cx, handle, last), "after {heights:?}");
    }
}

#[gpui::test]
fn a_list_scrolled_a_pixel_at_a_time_moves_every_time(cx: &mut TestAppContext) {
    for step in [0.25, 1.] {
        let (handle, last) = open_engines(cx, 480.);
        let start = list_offset(cx, handle);
        for moved in 1..=8 {
            scroll_list(cx, handle, px(step));
            assert_eq!(list_offset(cx, handle), start + px(step * moved as f32));
        }
        assert!(!shows_whole(cx, handle, last));
    }
}

#[gpui::test]
fn a_list_moves_with_every_small_scroll_at_every_display_and_interface_scale(
    cx: &mut TestAppContext,
) {
    let (host, handle) = opened(cx, 900., 480.);
    let last = many_engines(&host, cx);
    open_menu(
        cx,
        handle,
        "general.searchEngine",
        "popup:general.searchEngine",
    );
    for display in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_window_scale_factor_change(handle.into(), display);
        for percent in (80..=150).step_by(5) {
            set(
                &host,
                cx,
                "interfaceScale",
                (f64::from(percent) / 100.).into(),
            );
            scroll_list(cx, handle, px(-5000.));
            let start = list_offset(cx, handle);
            for moved in 1..=8 {
                scroll_list(cx, handle, px(0.25));
                let gone = list_offset(cx, handle) - start - px(0.25 * moved as f32);
                assert!(gone.abs() < px(0.01), "{percent}% on {display}: {gone:?}");
            }
            assert!(!shows_whole(cx, handle, last));
        }
    }
    crate::scale::set(1.);
}

#[gpui::test]
fn a_ticked_row_that_growing_brought_back_stays_in_view_when_the_window_shrinks(
    cx: &mut TestAppContext,
) {
    for by in [34., 5000.] {
        let (handle, last) = open_engines(cx, 480.);
        scroll_list(cx, handle, px(by));
        assert!(!shows_whole(cx, handle, last));
        resize(cx, handle, 1300.);
        assert!(shows_whole(cx, handle, last) && shows_whole(cx, handle, 0));
        resize(cx, handle, 480.);
        assert!(shows_whole(cx, handle, last), "scrolled by {by}");
    }
}

#[gpui::test]
fn a_ticked_row_scrolled_out_below_its_separator_never_pulls_the_list_back(
    cx: &mut TestAppContext,
) {
    the_separator_alone_never_pulls_the_list_back(cx, 1., px(1.));
}

#[gpui::test]
fn a_ticked_row_that_starts_at_the_end_of_a_scaled_list_never_pulls_it_back(
    cx: &mut TestAppContext,
) {
    for percent in (80..=150).step_by(5) {
        the_separator_alone_never_pulls_the_list_back(cx, f64::from(percent) / 100., px(0.));
    }
}

fn menu_rows(
    cx: &mut TestAppContext,
    handle: WindowHandle<SettingsWindowView>,
) -> gpui::ScrollHandle {
    let popup = handle.update(cx, |view, _, _| view.popup.clone());
    popup
        .expect("open")
        .read_with(cx, |popup, _| popup.rows().expect("a menu"))
}

fn open_menu_ticked_below_a_separator(
    cx: &mut TestAppContext,
    host: &Arc<MockUiHost>,
    handle: WindowHandle<SettingsWindowView>,
    (ticked, count): (usize, usize),
) {
    let trigger = Bounds::new(gpui::point(px(500.), px(100.)), size(px(60.), px(24.)));
    handle
        .update(cx, |view, window, cx| {
            let p = view.look.p;
            let popup = view.popup.clone();
            let row = |id: usize| NativeMenuItem {
                checked: id == ticked,
                ..NativeMenuItem::new(&format!("row{id}"), format!("Row {id}"), "")
            };
            let mut items: Vec<_> = (0..count).map(row).collect();
            items.insert(ticked, NativeMenuItem::separator());
            drop(crate::settings::fitted_menu::Popup::show(
                &popup, &**host, items, trigger, p, window, cx,
            ));
        })
        .expect("open");
    cx.run_until_parked();
}

#[gpui::test]
fn a_ticked_row_in_plain_view_keeps_its_place_without_its_separator(cx: &mut TestAppContext) {
    let (host, handle) = opened(cx, 900., 480.);
    open_menu_ticked_below_a_separator(cx, &host, handle, (1, 40));
    let list = menu_rows(cx, handle).bounds();
    let row = bounds(cx, handle, "menu-item:row1");
    scroll_at(cx, handle, list.center(), list.top() - row.top());
    let place = menu_rows(cx, handle).offset().y;
    assert_eq!(bounds(cx, handle, "menu-item:row1").top(), list.top());
    for height in [470., 300., 440., 480.] {
        resize(cx, handle, height);
        assert_eq!(menu_rows(cx, handle).offset().y, place, "at {height}");
    }
}

#[gpui::test]
fn the_up_key_leaves_the_list_alone_when_the_next_row_is_in_plain_view(cx: &mut TestAppContext) {
    let (host, handle) = opened(cx, 900., 480.);
    open_menu_ticked_below_a_separator(cx, &host, handle, (1, 40));
    let list = menu_rows(cx, handle).bounds();
    let row = bounds(cx, handle, "menu-item:row1");
    let above = bounds(cx, handle, "menu-item:row0");
    assert_eq!(
        row.top() - above.bottom(),
        px(10.5),
        "room for the separator"
    );
    visual(cx, handle).simulate_keystrokes("down");
    scroll_at(cx, handle, list.center(), list.top() - row.top());
    let place = menu_rows(cx, handle).offset().y;
    assert_eq!(bounds(cx, handle, "menu-item:row1").top(), list.top());
    visual(cx, handle).simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(menu_rows(cx, handle).offset().y, place);
    visual(cx, handle).simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(menu_rows(cx, handle).offset().y, px(0.), "row 0 was hidden");
}

fn the_separator_alone_never_pulls_the_list_back(cx: &mut TestAppContext, scale: f64, gap: Pixels) {
    let (host, handle) = opened(cx, 900., 480.);
    set(&host, cx, "interfaceScale", scale.into());
    assert_eq!(crate::scale::current(), crate::scale::sanitize(scale));
    open_menu_ticked_below_a_separator(cx, &host, handle, (20, 21));
    let list = |cx: &mut TestAppContext| menu_rows(cx, handle);
    let rows = list(cx);
    let row = bounds(cx, handle, "menu-item:row20");
    let room = rows.bounds();
    assert!(row.bottom() <= room.bottom(), "{row:?} in {room:?}");
    let hidden = room.bottom() - row.top() + gap;
    scroll_at(cx, handle, room.center(), hidden);
    let place = rows.offset().y;
    let whole = rows.bounds_for_item(20).expect("drawn");
    let line = whole.top() + place - crate::scale::px(ardia_theme::layout::panel::SEPARATOR_GAP);
    assert!(line < room.bottom(), "the separator shows");
    assert_eq!(
        bounds(cx, handle, "menu-item:row20").top(),
        room.bottom() + gap
    );
    resize(cx, handle, 478.);
    assert_ne!(list(cx).bounds(), room, "the list got shorter");
    assert_eq!(list(cx).offset().y, place, "at {scale}");
    crate::scale::set(1.);
}

#[gpui::test]
fn leaving_a_submenu_shows_the_row_it_came_from(cx: &mut TestAppContext) {
    let (host, handle) = opened(cx, 720., 480.);
    set(&host, cx, "interfaceScale", 1.5.into());
    let trigger = Bounds::new(gpui::point(px(500.), px(100.)), size(px(60.), px(24.)));
    handle
        .update(cx, |view, window, cx| {
            let p = view.look.p;
            let popup = view.popup.clone();
            let row = |id: String| NativeMenuItem::new(&id, id.clone(), "");
            let mut items: Vec<_> = (0..20).map(|n| row(format!("row{n}"))).collect();
            let mut colors: Vec<_> = (0..30).map(|n| row(format!("color{n}"))).collect();
            colors[20].checked = true;
            items.extend([
                NativeMenuItem::separator(),
                row("color".into()).children(colors),
            ]);
            items.extend((20..40).map(|n| row(format!("row{n}"))));
            drop(crate::settings::fitted_menu::Popup::show(
                &popup, &*host, items, trigger, p, window, cx,
            ));
        })
        .expect("open");
    cx.run_until_parked();
    let rows = |cx: &mut TestAppContext| {
        let popup = handle.update(cx, |view, _, _| view.popup.clone());
        popup
            .expect("open")
            .read_with(cx, |popup, _| popup.rows().expect("a menu"))
    };
    let in_view = |cx: &mut TestAppContext, selector| {
        let list = rows(cx).bounds();
        let row = bounds(cx, handle, selector);
        assert!(
            row.top() >= list.top() && row.bottom() <= list.bottom() + px(1.),
            "{row:?} in {list:?}"
        );
    };
    let press = |cx: &mut TestAppContext, keys: &str| {
        cx.simulate_keystrokes(handle.into(), keys);
        cx.run_until_parked();
    };
    let there_and_back = |cx: &mut TestAppContext| {
        let place = rows(cx).offset().y;
        assert!(place < px(0.), "the menu scrolls");
        for open in ["right", "enter"] {
            press(cx, open);
            in_view(cx, "menu-item:color20");
            press(cx, "left");
            in_view(cx, "menu-item:color");
            assert_eq!(rows(cx).offset().y, place);
        }
    };
    press(cx, &["down"; 20].join(" "));
    there_and_back(cx);
    let list = rows(cx).bounds();
    let above = list.top() - bounds(cx, handle, "menu-item:color").top();
    visual(cx, handle).simulate_event(gpui::ScrollEvent {
        position: list.center(),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), above)),
        ..Default::default()
    });
    cx.run_until_parked();
    let top = bounds(cx, handle, "menu-item:color").top();
    assert_eq!(top, list.top(), "its dividing line is out of view");
    there_and_back(cx);
    press(cx, "enter");
    in_view(cx, "menu-item:color20");
    for (by, ticked_shows) in [(-20., true), (100., false)] {
        let before = rows(cx).offset().y;
        let list = rows(cx).bounds();
        scroll_at(cx, handle, list.center(), px(by));
        let place = rows(cx).offset().y;
        assert_eq!(place, before + px(by));
        let ticked = bounds(cx, handle, "menu-item:color20");
        assert_eq!(ticked.bottom() <= list.bottom(), ticked_shows);
        press(cx, "left");
        in_view(cx, "menu-item:color");
        press(cx, "right");
        assert_eq!(rows(cx).offset().y, place, "scrolled by {by}");
    }
    for (key, row) in [("home", "menu-back"), ("end", "menu-item:color29")] {
        press(cx, key);
        in_view(cx, row);
        let place = rows(cx).offset().y;
        press(cx, "left");
        in_view(cx, "menu-item:color");
        press(cx, "right");
        assert_eq!(rows(cx).offset().y, place, "after {key}");
        in_view(cx, row);
    }
    crate::scale::set(1.);
}

fn shortcut_fields(
    cx: &mut TestAppContext,
    (width, scale): (f32, f64),
    keys: &str,
    held: Modifiers,
) -> [Bounds<Pixels>; 2] {
    let (host, handle) = opened(cx, width, 1400.);
    set(&host, cx, "interfaceScale", scale.into());
    for id in ["newTab", "closeTab"] {
        let shortcut = Keys::parse_glyphs(keys);
        assert!(shortcut.is_some());
        host.store()
            .dispatch(Action::SetShortcut {
                id: id.into(),
                shortcut,
            })
            .expect("bound");
    }
    let back = gpui::MouseButton::Navigate(gpui::NavigationDirection::Back);
    let recorded = crate::settings::mouse_stored(back, held).expect("a side button");
    set(
        &host,
        cx,
        "mouseShortcuts",
        serde_json::json!({ "newTab": recorded }),
    );
    let mut visual = visual(cx, handle);
    let pane = visual
        .debug_bounds("settings-pane:Shortcuts")
        .expect("the pane");
    visual.simulate_click(pane.center(), Modifiers::none());
    visual.run_until_parked();
    let fields = [
        bounds(cx, handle, concat!("shortcut", ":newTab")),
        bounds(cx, handle, "shortcut-mouse:newTab"),
    ];
    let card = bounds(cx, handle, "settings-card");
    let words = [
        bounds(cx, handle, "shortcut-title:newTab"),
        bounds(cx, handle, "shortcut-row:newTab:detail"),
    ];
    let [title, detail] = words;
    let end = card.right() - (title.left() - card.left());
    for part in fields.iter().chain(&words) {
        assert!(
            part.left() >= title.left() && part.right() <= end + px(1.),
            "{part:?} in {title:?} to {end:?} at {width}"
        );
    }
    let needed = text_width(cx, handle, "New tab").max(crate::scale::px(120.));
    assert!(title.size.width >= needed, "{title:?} needs {needed:?}");
    assert!(!fields[0].intersects(&fields[1]), "{fields:?}");
    let reset = crate::scale::px(
        ardia_theme::tokens::icon_button::S.box_size + 2. * ardia_theme::tokens::space::L,
    );
    for field in fields {
        let below = field.top() >= detail.bottom();
        assert!(
            below || field.left() + px(1.) >= title.right() + reset,
            "{field:?} meets {title:?} or its reset button at {width}"
        );
    }
    assert!(title.bottom() <= detail.top(), "{title:?} {detail:?}");
    fields
}

const ALL: Modifiers = Modifiers {
    control: true,
    alt: true,
    shift: true,
    platform: true,
    function: false,
};

#[gpui::test]
fn two_long_shortcut_fields_wrap_in_a_narrow_settings_window(cx: &mut TestAppContext) {
    let mut sizes = Vec::new();
    for width in [720., 900., 1400.] {
        let [keys, mouse] = shortcut_fields(cx, (width, 1.), "⌃⌥⇧⌘⌫", ALL);
        let below = mouse.top() >= keys.bottom();
        assert!(
            below || keys.right() < mouse.left(),
            "{keys:?} {mouse:?} at {width}"
        );
        assert!(
            below || PLATFORM == Platform::Mac,
            "{keys:?} {mouse:?} at {width}"
        );
        sizes.push([keys.size, mouse.size]);
    }
    assert!(sizes.iter().all(|size| *size == sizes[0]), "{sizes:?}");
}

#[gpui::test]
fn long_shortcut_fields_go_below_the_title_when_the_row_has_no_room(cx: &mut TestAppContext) {
    for keys in ["⌃⌥⇧⌘⌫", "🌐⌃⌥⇧⌘⌫"] {
        let fields = shortcut_fields(cx, (720., 1.5), keys, ALL);
        let handle = cx.windows().last().and_then(|window| window.downcast());
        let detail = bounds(cx, handle.expect("Settings"), "shortcut-row:newTab:detail");
        for field in fields {
            assert!(field.top() >= detail.bottom(), "{field:?} {detail:?}");
            let two_lines = field.size.height > crate::scale::px(40.);
            assert!(two_lines || PLATFORM == Platform::Mac, "{field:?}");
        }
    }
    crate::scale::set(1.);
}

#[gpui::test]
fn the_long_hide_tabs_shortcut_leaves_its_title_room(cx: &mut TestAppContext) {
    let (host, handle) = opened(cx, 720., 660.);
    set(&host, cx, "interfaceScale", 1.5.into());
    let shortcut = Keys::parse_glyphs("⌃⌥⇧⌘⌫");
    host.store()
        .dispatch(Action::SetShortcut {
            id: "toggleSidebar".into(),
            shortcut,
        })
        .expect("bound");
    cx.run_until_parked();
    handle
        .update(cx, |view, _, cx| view.reveal("tabs.autoHideTabs", cx))
        .expect("open");
    let detail = bounds(cx, handle, "setting:tabs.autoHideTabs:detail");
    let row = bounds(cx, handle, "setting:tabs.autoHideTabs");
    let field = bounds(cx, handle, concat!("tabs-shortcut", ":toggleSidebar"));
    let toggle = bounds(cx, handle, "toggle:autoHideTabs");
    assert!(detail.size.width >= crate::scale::px(120.), "{detail:?}");
    assert!(field.top() >= detail.bottom(), "{field:?} {detail:?}");
    assert!(field.left() >= row.left(), "{field:?} in {row:?}");
    assert!(field.right() <= toggle.left(), "{field:?} {toggle:?}");
    assert!(toggle.right() <= row.right(), "{toggle:?} in {row:?}");
    crate::scale::set(1.);
}

#[gpui::test]
fn two_shorter_shortcut_fields_stay_on_one_line(cx: &mut TestAppContext) {
    let shift = Modifiers::shift();
    for width in [900., 1400.] {
        let [keys, mouse] = shortcut_fields(cx, (width, 1.), "⌃⌥⇧⌘Y", shift);
        assert_eq!(keys.top(), mouse.top(), "at {width}");
    }
}
