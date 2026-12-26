use std::cell::Cell;
use std::sync::Arc;

use ardia_state::Action;
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::WindowKind;
use gpui::{
    AnyWindowHandle, Bounds, DisplayId, Pixels, TestAppContext, VisualTestContext, WindowId, point,
    px, size,
};

use super::support::{AnyWindow, Browser};
use crate::keybindings::page_keyboard::set_page_keyboard_owner;
use crate::little_search::{
    BAR_WIDTH, FROM_TOP, LIST_PADDING, SHADOW_ROOM, panel_width, placed_origin, window_size,
};
use crate::mock::MockUiHost;
use crate::{OpenWindowTarget, UiHost, open_little_ardia_window};

fn second_display() -> Bounds<Pixels> {
    Bounds::new(point(px(1920.), px(0.)), size(px(1280.), px(800.)))
}

fn with_the_pointer_on_a_second_display(cx: &TestAppContext) -> DisplayId {
    let id = DisplayId::new(2);
    cx.simulate_display_beside(id, second_display());
    cx.simulate_pointer_position(id, point(px(2000.), px(300.)));
    id
}

fn little(host: &Arc<MockUiHost>, from_link: bool, cx: &mut TestAppContext) -> AnyWindowHandle {
    let window_id = host
        .open_window(WindowKind::LittleArdia, Some("https://news.example/"))
        .expect("a little window");
    let host: Arc<dyn UiHost> = host.clone();
    let target = OpenWindowTarget {
        window_id,
        from_link,
        ..OpenWindowTarget::default()
    };
    cx.update(|cx| open_little_ardia_window(host, target, cx))
        .expect("little ardia opens")
}

fn place(window: AnyWindowHandle, cx: &mut TestAppContext) -> (Option<DisplayId>, Bounds<Pixels>) {
    cx.update(|cx| {
        window.with_view(cx, |_, window, cx| {
            (window.display(cx).map(|d| d.id()), window.bounds())
        })
    })
}

#[gpui::test]
fn a_link_opens_little_ardia_on_the_display_with_the_pointer(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let second = with_the_pointer_on_a_second_display(cx);
    assert!(cx.update(|cx| cx.active_window()).is_some());

    let clicked = little(&browser.host, true, cx);
    let (display, bounds) = place(clicked, cx);
    assert_eq!(display, Some(second));
    assert_eq!(bounds.center(), second_display().center());
    assert!(bounds.size.width < second_display().size.width);
}

#[test]
fn the_search_bar_stays_whole_on_a_short_display_and_keeps_its_place_on_a_tall_one() {
    let bar = [1044., 663.];
    let top = |height: f32| placed_origin([0., 100., 1280., height], bar)[1] - 100.;
    assert_eq!(top(720.), 720. - 663.);
    assert_eq!(top(600.), 0.);
    let tall = 1080. * FROM_TOP - SHADOW_ROOM;
    assert!((top(1080.) - tall).abs() < 0.01);
}

#[gpui::test]
fn every_suggestion_can_be_reached_on_a_display_lower_than_the_search_bar(cx: &mut TestAppContext) {
    let browser = Browser::open_with(cx, |host| {
        host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set("interfaceScale", serde_json::json!(1.5)),
            from_sync: false,
        });
    });
    for index in 0..10 {
        browser.new_tab(cx, &format!("https://sample-{index}.example/"));
    }
    let low = Bounds::new(point(px(1920.), px(0.)), size(px(1280.), px(600.)));
    let second = DisplayId::new(2);
    cx.simulate_display_beside(second, low);
    cx.simulate_pointer_position(second, low.center());
    browser.visual(cx).deactivate_window();
    let search = cx
        .update(|cx| crate::little_search::open(browser.host.clone(), true, cx))
        .expect("the search bar opens");
    let (display, bounds) = place(search, cx);
    assert_eq!(display, Some(second));
    assert_eq!((bounds.top(), bounds.bottom()), (low.top(), low.bottom()));

    let mut search = VisualTestContext::from_window(search, cx);
    search.simulate_input("sample");
    search.run_until_parked();
    let end = bounds.size.height - crate::scale::px(SHADOW_ROOM);
    let row = |search: &mut VisualTestContext, selector: &'static str| {
        search.debug_bounds(selector).expect("a suggestion")
    };
    assert!(row(&mut search, "little-search-row-7").bottom() > end);
    for _ in 0..7 {
        search.simulate_keystrokes("down");
        search.run_until_parked();
    }
    assert!(row(&mut search, "little-search-row-7").bottom() <= end);
    let field = row(&mut search, "little-search-input");
    assert!(field.top() >= crate::scale::px(SHADOW_ROOM));
    assert!(row(&mut search, "little-search-row-0").top() < field.bottom());
}

#[gpui::test]
fn the_search_bar_shrinks_only_on_a_display_narrower_than_its_window(cx: &mut TestAppContext) {
    let mut id = 1;
    for scale in [1.0, 1.25, 1.5] {
        let browser = Browser::open_with(cx, |host| {
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new().set("interfaceScale", serde_json::json!(scale)),
                from_sync: false,
            });
        });
        let long = "a-long-address-".repeat(12);
        browser.new_tab(cx, &format!("https://sample.example/{long}"));
        let [whole, _] = window_size(scale as f32);
        for width in [420., 640., 800., whole - 1., whole, whole + 1., 1920.] {
            id += 1;
            let left = 4000. * id as f32;
            let display = Bounds::new(point(px(left), px(0.)), size(px(width), px(1000.)));
            cx.simulate_display_beside(DisplayId::new(id), display);
            cx.simulate_pointer_position(DisplayId::new(id), display.center());
            browser.visual(cx).deactivate_window();
            let search = cx
                .update(|cx| crate::little_search::open(browser.host.clone(), true, cx))
                .expect("the search bar opens");
            let (shown_on, bounds) = place(search, cx);
            let case = format!("{width} wide at scale {scale}");
            assert_eq!(shown_on, Some(DisplayId::new(id)), "{case}");
            assert_eq!(f32::from(bounds.size.width), whole.min(width), "{case}");
            assert_eq!(bounds.center().x, display.center().x, "{case}");

            let mut visual = VisualTestContext::from_window(search, cx);
            visual.simulate_input("sample");
            visual.run_until_parked();
            let drawn = |visual: &mut VisualTestContext, selector: &'static str| {
                visual.debug_bounds(selector).expect("it is drawn")
            };
            let row = drawn(&mut visual, "little-search-row-0");
            let inset = f32::from(crate::scale::px(SHADOW_ROOM + LIST_PADDING));
            let right = f32::from(bounds.size.width) - inset;
            let sides = [
                f32::from(row.left()) - inset,
                f32::from(row.right()) - right,
            ];
            assert!(sides.iter().all(|off| off.abs() < 1.6), "{case}: {sides:?}");
            for inner in ["little-search-title-0", "little-search-input"] {
                assert!(drawn(&mut visual, inner).right() <= row.right(), "{case}");
            }
            if width >= whole {
                let bar = f32::from(crate::scale::px(BAR_WIDTH - 2. * LIST_PADDING));
                assert!((f32::from(row.size.width) - bar).abs() < 2.6, "{case}");
            }
            visual.update(|window, _| window.remove_window());
        }
    }
}

#[test]
fn the_search_panel_ignores_a_rounded_window_and_never_turns_inside_out() {
    let whole = BAR_WIDTH + 2. * SHADOW_ROOM;
    for window in [whole + 900., whole, whole - 0.7] {
        assert_eq!(panel_width(window), BAR_WIDTH, "{window}");
    }
    assert_eq!(panel_width(whole - 163.), BAR_WIDTH - 163.);
    assert_eq!(panel_width(10.), 0.);
}

#[gpui::test]
fn a_shortcut_in_ardia_keeps_little_ardia_on_the_display_of_its_window(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let first = place(browser.handle.into(), cx).0;
    let second = with_the_pointer_on_a_second_display(cx);
    assert_ne!(first, Some(second));

    let asked = little(&browser.host, false, cx);
    assert_eq!(place(asked, cx).0, first);
}

#[gpui::test]
fn a_shortcut_pressed_in_a_page_counts_as_pressed_in_its_window(cx: &mut TestAppContext) {
    thread_local! {
        static PAGE_OF: Cell<Option<WindowId>> = const { Cell::new(None) };
    }
    let browser = Browser::open(cx);
    let window: AnyWindowHandle = browser.handle.into();
    let first = place(window, cx).0;
    let second = with_the_pointer_on_a_second_display(cx);
    browser.visual(cx).deactivate_window();
    assert!(cx.update(|cx| cx.active_window()).is_none());
    PAGE_OF.set(Some(window.window_id()));
    set_page_keyboard_owner(|| PAGE_OF.get());

    let asked = little(&browser.host, false, cx);
    assert_eq!(place(asked, cx).0, first);
    let clicked = little(&browser.host, true, cx);
    assert_eq!(place(clicked, cx).0, Some(second));
    set_page_keyboard_owner(|| None);
}

#[gpui::test]
fn from_another_app_little_ardia_and_its_search_open_where_the_pointer_is(cx: &mut TestAppContext) {
    let second = with_the_pointer_on_a_second_display(cx);
    let host = MockUiHost::fresh();
    assert!(cx.update(|cx| cx.active_window()).is_none());

    let summoned = little(&host, false, cx);
    assert_eq!(place(summoned, cx).0, Some(second));

    let other = MockUiHost::fresh();
    cx.update(|cx| summoned.update(cx, |_, window, _| window.remove_window()))
        .expect("closes");
    cx.run_until_parked();
    let search = cx
        .update(|cx| crate::little_search::open(other, true, cx))
        .expect("the search bar opens");
    let (display, bounds) = place(search, cx);
    assert_eq!(display, Some(second));
    assert_eq!(bounds.center().x, second_display().center().x);
    assert!(bounds.top() >= second_display().top() && bounds.bottom() <= second_display().bottom());
}
