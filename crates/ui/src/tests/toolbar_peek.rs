use gpui::{Modifiers, TestAppContext, point, px};
use state::Action;
use state::model::TabLayout;
use state::settings::SettingsPatch;

use super::support::{Browser, InWindow, SteppedClock};
use crate::UiHost;
use crate::content::auto_hide::{GLIDE, PEEK_DELAY, STRIP_HEIGHT, UNPEEK_DELAY, with_motion};
use crate::sidebar::motion_clock;

#[gpui::test]
fn the_hovered_toolbar_paints_and_takes_input_above_the_page(cx: &mut TestAppContext) {
    assert_toolbar_peek(cx, false);
}

#[gpui::test]
fn the_hovered_compact_toolbar_paints_and_takes_input_above_the_page(cx: &mut TestAppContext) {
    assert_toolbar_peek(cx, true);
}

fn assert_toolbar_peek(cx: &mut TestAppContext, compact: bool) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.host.set_native_views(
        tab.clone(),
        Some(engine::NativeViewHandle(
            0x4200_0100 as *mut std::ffi::c_void,
        )),
        None,
    );
    browser.patch(
        cx,
        SettingsPatch::new()
            .set("hideToolbarWhileScrolling", true)
            .set("compactToolbar", compact),
    );
    let full = browser.drawn(cx, "toolbar");
    browser.host.scroll_toolbar_down(&tab);
    browser.redraw(cx);
    with_motion(&browser.window, |motion| {
        assert!(motion.collapsed);
    });
    motion_clock::advance(GLIDE);
    browser.redraw(cx);

    let page = browser.drawn(cx, "page");
    assert_eq!(page.top(), full.top() + px(STRIP_HEIGHT));
    assert!(browser.bounds(cx, "toolbar").is_none());
    let overlap = point(full.center().x, (page.top() + full.bottom()) / 2.0);
    assert!(
        cx.hit_test_native_view(browser.handle.into(), overlap)
            .is_some()
    );

    browser.visual(cx).simulate_mouse_move(
        point(full.center().x, full.top() + px(5.0)),
        None,
        Modifiers::none(),
    );
    with_motion(&browser.window, |motion| {
        assert!(motion.hover_since.is_some());
    });
    motion_clock::advance(PEEK_DELAY);
    browser.redraw(cx);
    assert_eq!(browser.bounds(cx, "toolbar"), Some(full));
    assert_eq!(browser.bounds(cx, "page"), Some(page));

    cx.in_window(browser.handle.into(), |_, window, _| {
        let scene = window.rendered_scene().flatten_groups();
        let native = scene
            .attached_native_views()
            .next()
            .expect("the native page");
        let at = overlap.scale(window.scale_factor());
        assert!(
            scene.quads.iter().any(|quad| {
                quad.order > native.order
                    && quad.bounds.contains(&at)
                    && quad.content_mask.bounds.contains(&at)
                    && quad
                        .background
                        .as_solid()
                        .is_some_and(|color| color.is_opaque())
            }),
            "the toolbar should paint an opaque background over the page at {at:?}"
        );
    });
    assert!(
        cx.hit_test_native_view(browser.handle.into(), overlap)
            .is_none()
    );
    assert!(
        cx.hit_test_native_view(browser.handle.into(), page.center())
            .is_some()
    );

    let mut visual = browser.visual(cx);
    visual.simulate_mouse_move(overlap, None, Modifiers::none());
    assert!(with_motion(&browser.window, |motion| motion
        .leave_at
        .is_none()));
    visual.simulate_mouse_move(page.center(), None, Modifiers::none());
    with_motion(&browser.window, |motion| {
        assert!(motion.leave_at.is_some());
    });
    motion_clock::advance(UNPEEK_DELAY);
    browser.redraw(cx);
    assert!(browser.bounds(cx, "toolbar").is_none());
    assert_eq!(browser.bounds(cx, "page"), Some(page));
    assert!(
        cx.hit_test_native_view(browser.handle.into(), overlap)
            .is_some()
    );
}

#[gpui::test]
fn leaving_page_full_screen_keeps_the_page_clear_of_old_toolbar_peeks(cx: &mut TestAppContext) {
    assert_toolbar_return(cx, true);
}

#[gpui::test]
fn moving_the_address_bar_back_from_the_sidebar_does_not_revive_a_peek(cx: &mut TestAppContext) {
    assert_toolbar_return(cx, false);
}

fn assert_toolbar_return(cx: &mut TestAppContext, fullscreen: bool) {
    let _clock = SteppedClock::start();
    for opened in [true, false] {
        let browser = Browser::open(cx);
        let tab = browser.active();
        browser.host.set_native_views(
            tab.clone(),
            Some(engine::NativeViewHandle(
                0x4200_0100 as *mut std::ffi::c_void,
            )),
            None,
        );
        browser.patch(
            cx,
            SettingsPatch::new().set("hideToolbarWhileScrolling", true),
        );
        let full = browser.drawn(cx, "toolbar");
        browser.host.scroll_toolbar_down(&tab);
        browser.redraw(cx);
        motion_clock::advance(GLIDE);
        browser.redraw(cx);
        let page = browser.drawn(cx, "page");
        let strip = browser.drawn(cx, "toolbar-collapsed");
        browser
            .visual(cx)
            .simulate_mouse_move(strip.center(), None, Modifiers::none());
        assert!(with_motion(&browser.window, |m| m.hover_since.is_some()));
        if opened {
            motion_clock::advance(PEEK_DELAY);
            browser.redraw(cx);
            assert_eq!(browser.bounds(cx, "toolbar"), Some(full));
        }
        let hide = |cx: &mut TestAppContext, hidden| {
            if fullscreen {
                super::support::page_full_screen(&browser, cx, &tab, hidden);
            } else {
                let position = if hidden { "sidebar" } else { "toolbar" };
                browser.patch(cx, SettingsPatch::new().set("addressBar", position));
            }
        };
        hide(cx, true);
        assert!(browser.bounds(cx, "toolbar-collapsed").is_none());
        let top = point(page.center().x, page.top() + px(1.0));
        browser
            .visual(cx)
            .simulate_mouse_move(top, None, Modifiers::none());
        motion_clock::advance(PEEK_DELAY + UNPEEK_DELAY);
        hide(cx, false);
        assert_eq!(browser.bounds(cx, "page"), Some(page));
        assert!(
            cx.hit_test_native_view(browser.handle.into(), top)
                .is_some(),
            "the toolbar covered the top of the page on return (opened = {opened})"
        );
        assert!(browser.bounds(cx, "toolbar").is_none());
    }
}

#[gpui::test]
fn the_toolbar_can_shrink_above_a_bookmarks_bar(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    browser.patch(
        cx,
        SettingsPatch::new()
            .set("hideToolbarWhileScrolling", true)
            .set("bookmarksBar", "always"),
    );
    let profile = browser.profile();
    crate::pages::bookmarks::edits::add_url_to_bar(
        browser.host.store(),
        &profile,
        "Example",
        "https://example.com",
    )
    .expect("a bookmark");
    browser.redraw(cx);
    let toolbar = browser.drawn(cx, "toolbar");
    let bookmarks = browser.drawn(cx, "bookmarks-bar");
    browser.host.scroll_toolbar_down(&browser.active());
    browser.redraw(cx);
    motion_clock::advance(GLIDE);
    browser.redraw(cx);

    assert!(browser.bounds(cx, "toolbar").is_none());
    let collapsed = browser.drawn(cx, "toolbar-collapsed");
    assert_eq!(collapsed.size.height, px(STRIP_HEIGHT));
    assert_eq!(collapsed.top(), toolbar.top());
    let shrunk_bookmarks = browser.drawn(cx, "bookmarks-bar");
    assert_eq!(shrunk_bookmarks.top(), collapsed.bottom());
    assert_eq!(shrunk_bookmarks.size, bookmarks.size);
}

#[gpui::test]
fn scrolling_down_glides_the_toolbar_shut_on_its_own_frames(cx: &mut TestAppContext) {
    let _stepped = SteppedClock::start();
    let browser = Browser::open(cx);
    browser.patch(
        cx,
        SettingsPatch::new().set("hideToolbarWhileScrolling", true),
    );
    let full = browser.drawn(cx, "toolbar");
    let tab = browser.active();
    for _ in 0..2 {
        browser.host.scroll_toolbar_down(&tab);
        cx.run_until_parked();
        let mut frames = 0;
        for _ in 0..30 {
            motion_clock::advance(GLIDE / 8);
            frames += cx.in_window(browser.handle.into(), |_, window, cx| {
                window.simulate_next_frame(cx)
            });
            cx.run_until_parked();
        }
        assert!(frames > 0, "the collapse asks for its own frames");
        assert_settled(&browser, cx);
        let page = browser.drawn(cx, "page");
        assert_eq!(page.top(), full.top() + px(STRIP_HEIGHT));
        assert!(browser.bounds(cx, "toolbar").is_none());

        browser.host.reveal_toolbar(&tab);
        cx.run_until_parked();
        for _ in 0..30 {
            motion_clock::advance(GLIDE / 8);
            cx.in_window(browser.handle.into(), |_, window, cx| {
                window.simulate_next_frame(cx)
            });
            cx.run_until_parked();
        }
        assert_eq!(browser.bounds(cx, "toolbar"), Some(full));
        assert_settled(&browser, cx);
    }
}

fn assert_settled(browser: &Browser, cx: &mut TestAppContext) {
    motion_clock::advance(GLIDE);
    let frames = cx.in_window(browser.handle.into(), |_, window, cx| {
        window.simulate_next_frame(cx)
    });
    cx.run_until_parked();
    let after = cx.in_window(browser.handle.into(), |_, window, cx| {
        window.simulate_next_frame(cx)
    });
    assert_eq!(
        (frames, after),
        (0, 0),
        "a settled toolbar stops asking for frames"
    );
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PageFrame {
    held: f32,
    height: f32,
    top: f32,
    shown_top: f32,
    shown_bottom: f32,
    round_visible_clip: bool,
}

fn page_frame(browser: &Browser, cx: &mut TestAppContext) -> PageFrame {
    let held = f32::from(browser.drawn(cx, "page-held").size.height);
    cx.in_window(browser.handle.into(), |_, window, _| {
        let scale = window.scale_factor();
        let scene = window.rendered_scene().flatten_groups();
        let native = scene
            .attached_native_views()
            .next()
            .expect("the native page");
        let shown = native.bounds.intersect(&native.content_mask.bounds);
        PageFrame {
            held,
            height: native.bounds.size.height.0 / scale,
            top: native.bounds.origin.y.0 / scale,
            shown_top: shown.origin.y.0 / scale,
            shown_bottom: (shown.origin.y.0 + shown.size.height.0) / scale,
            round_visible_clip: native.round_visible_clip,
        }
    })
}

fn glide_frames(browser: &Browser, cx: &mut TestAppContext) -> Vec<PageFrame> {
    let mut frames = vec![page_frame(browser, cx)];
    for _ in 0..40 {
        motion_clock::advance(GLIDE / 32);
        cx.in_window(browser.handle.into(), |_, window, cx| {
            window.simulate_next_frame(cx)
        });
        cx.run_until_parked();
        frames.push(page_frame(browser, cx));
    }
    frames
}

fn sizes(frames: &[PageFrame], size: impl Fn(&PageFrame) -> f32) -> Vec<f32> {
    let mut sizes: Vec<f32> = Vec::new();
    for frame in frames {
        if sizes.last() != Some(&size(frame)) {
            sizes.push(size(frame));
        }
    }
    sizes
}

#[gpui::test]
fn the_page_keeps_one_size_while_the_toolbar_glides(cx: &mut TestAppContext) {
    let _stepped = SteppedClock::start();
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.host.set_native_views(
        tab.clone(),
        Some(engine::NativeViewHandle(
            0x4200_0200 as *mut std::ffi::c_void,
        )),
        None,
    );
    browser.patch(
        cx,
        SettingsPatch::new().set("hideToolbarWhileScrolling", true),
    );
    let full = browser.drawn(cx, "toolbar");
    let shown = page_frame(&browser, cx);
    let card_bottom = shown.shown_bottom;
    let travel = f32::from(full.size.height) - STRIP_HEIGHT;

    browser.host.scroll_toolbar_down(&tab);
    cx.run_until_parked();
    let collapse: Vec<PageFrame> = std::iter::once(shown)
        .chain(glide_frames(&browser, cx))
        .collect();
    let collapsed = *collapse.last().expect("a frame");
    assert_eq!(
        sizes(&collapse, |frame| frame.height),
        vec![shown.height, collapsed.height],
        "the page changes size once as the toolbar collapses: {collapse:?}"
    );
    assert_eq!(
        sizes(&collapse, |frame| frame.held),
        vec![shown.held, collapsed.held],
        "the held page changes size once as the toolbar collapses: {collapse:?}"
    );
    assert!((collapsed.height - shown.height - travel).abs() < 0.5);

    browser.host.reveal_toolbar(&tab);
    cx.run_until_parked();
    let show: Vec<PageFrame> = std::iter::once(collapsed)
        .chain(glide_frames(&browser, cx))
        .collect();
    assert_eq!(
        sizes(&show, |frame| frame.height),
        vec![collapsed.height, shown.height],
        "the page changes size once as the toolbar comes back: {show:?}"
    );
    assert_eq!(
        sizes(&show, |frame| frame.held),
        vec![collapsed.held, shown.held],
        "the held page changes size once as the toolbar comes back: {show:?}"
    );
    assert_eq!(*show.last().expect("a frame"), shown);

    assert!(!shown.round_visible_clip);
    assert!(!collapsed.round_visible_clip);
    assert!(
        collapse
            .iter()
            .any(|frame| frame.height > frame.shown_bottom - frame.shown_top + 0.5),
        "collapse glides through clipped overhang frames: {collapse:?}"
    );
    assert!(
        show.iter()
            .any(|frame| frame.height > frame.shown_bottom - frame.shown_top + 0.5),
        "show glides through clipped overhang frames: {show:?}"
    );
    for frame in collapse.iter().chain(&show) {
        assert_eq!(
            frame.top, frame.shown_top,
            "the page's top edge follows the toolbar: {frame:?}"
        );
        assert!(
            (frame.shown_bottom - card_bottom).abs() < 0.5,
            "the page reaches the card's bottom on every frame: {frame:?}"
        );
        if frame.height > frame.shown_bottom - frame.shown_top + 0.5 {
            assert!(
                frame.round_visible_clip,
                "clipped overhang frames round the visible bottom corners: {frame:?}"
            );
        }
    }
    let tops: Vec<f32> = collapse.iter().map(|frame| frame.top).collect();
    assert!(
        tops.windows(2).all(|pair| pair[1] <= pair[0]) && tops.first() > tops.last(),
        "the page glides up with the toolbar: {tops:?}"
    );
}

#[gpui::test]
fn the_floating_command_bar_leaves_a_scroll_compacted_toolbar_and_page_still(
    cx: &mut TestAppContext,
) {
    for layout in [TabLayout::Sidebar, TabLayout::Top] {
        for compact in [false, true] {
            for (keys, patch) in [
                (
                    "cmd-t",
                    SettingsPatch::new().set("newTabOpens", "commandBar"),
                ),
                (
                    "cmd-l",
                    SettingsPatch::new().set("commandBarPlacement", "centred"),
                ),
            ] {
                let case = format!("{keys} in {layout:?} tabs, compact toolbar {compact}");
                let browser = Browser::open(cx);
                let tab = browser.active();
                browser.act(
                    cx,
                    Action::SetTabLayout {
                        window: Some(browser.window.clone()),
                        layout,
                    },
                );
                browser.patch(
                    cx,
                    patch
                        .set("hideToolbarWhileScrolling", true)
                        .set("compactToolbar", compact),
                );
                let full = browser.drawn(cx, "toolbar");
                browser.host.scroll_toolbar_down(&tab);
                browser.redraw(cx);
                with_motion(&browser.window, |motion| {
                    assert!(motion.collapsed, "{case}");
                    motion.start = None;
                });
                browser.redraw(cx);
                let page = browser.drawn(cx, "page");
                assert_eq!(page.top(), full.top() + px(STRIP_HEIGHT), "{case}");

                browser.keys(cx, keys);
                assert!(browser.view(cx, |view| view.panel().is_open()), "{case}");
                assert!(browser.host.scrolled_down(&tab), "{case}");
                with_motion(&browser.window, |motion| {
                    assert!(
                        motion.collapsed && motion.start.is_none() && !motion.peek,
                        "{case}: the toolbar never starts to glide open"
                    );
                });
                browser.redraw(cx);
                assert!(browser.bounds(cx, "toolbar").is_none(), "{case}");
                assert!(browser.bounds(cx, "toolbar-collapsed").is_some(), "{case}");
                assert_eq!(browser.bounds(cx, "page"), Some(page), "{case}");
            }
        }
    }
}

#[gpui::test]
fn the_collapsed_toolbar_slides_below_a_peeked_hidden_strip(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.host.set_native_views(
        tab.clone(),
        Some(engine::NativeViewHandle(
            0x4200_0300 as *mut std::ffi::c_void,
        )),
        None,
    );
    browser.set_tab_layout(cx, TabLayout::Top);
    browser.patch(
        cx,
        SettingsPatch::new()
            .set("autoHideTabs", true)
            .set("hideToolbarWhileScrolling", true),
    );
    browser.update(cx, |view, _, _| view.snap_dock(0.0));
    browser.redraw(cx);
    browser.host.scroll_toolbar_down(&tab);
    browser.redraw(cx);
    motion_clock::advance(GLIDE);
    browser.redraw(cx);
    let resting = browser.drawn(cx, "toolbar-collapsed");
    assert!(browser.bounds(cx, "strip-peek").is_none());

    browser.visual(cx).simulate_mouse_move(
        point(resting.center().x, px(2.0)),
        None,
        Modifiers::none(),
    );
    assert!(
        crate::sidebar::tab_strip::with_peek(&browser.window, |peek| peek.out),
        "hovering the top edge opens the auto-hidden strip over the collapsed toolbar"
    );
    motion_clock::advance(crate::sidebar::tab_strip::PEEK_IN);
    browser.redraw(cx);

    let card_top = px(theme::layout::tab_strip::CARD_TOP);
    let peek = browser.drawn(cx, "strip-peek");
    assert_eq!((peek.top(), peek.bottom()), (px(0.0), card_top));
    let slid = browser.drawn(cx, "toolbar-collapsed");
    assert_eq!(
        slid.top(),
        card_top,
        "the collapsed toolbar slides down below the peeked strip, as the full toolbar does, instead of covering it under the traffic lights"
    );
    assert_eq!(slid.size.width, resting.size.width);
    let lights = browser.view(cx, |view| {
        let layout = view.layout.expect("a laid out window");
        layout.shown_lights(layout.strip_cover(1.0))
    });
    if let Some([_, center]) = lights {
        assert!(
            px(center) < slid.top(),
            "the traffic lights at y={center} sit in the strip band above the collapsed toolbar at {:?}",
            slid.top()
        );
    }
}

fn assert_peeked_hidden_strip_above_page(
    cx: &mut TestAppContext,
    patch: SettingsPatch,
    scroll_down: bool,
    page_slots: bool,
) {
    let _clock = SteppedClock::start();
    let card_top = theme::layout::tab_strip::CARD_TOP;
    let browser = if page_slots {
        Browser::open_with(cx, |host| host.enable_page_slots())
    } else {
        Browser::open(cx)
    };
    let tab = browser.active();
    let second = browser.new_tab(cx, "https://second.example/");
    browser.activate_tab(cx, &tab);
    browser.host.set_native_views(
        tab.clone(),
        Some(engine::NativeViewHandle(
            0x4200_0400 as *mut std::ffi::c_void,
        )),
        None,
    );
    browser.set_tab_layout(cx, TabLayout::Top);
    browser.patch(cx, patch);
    browser.update(cx, |view, _, _| view.snap_dock(0.0));
    browser.redraw(cx);
    if scroll_down {
        browser.host.scroll_toolbar_down(&tab);
        browser.redraw(cx);
        motion_clock::advance(GLIDE);
        browser.redraw(cx);
    }
    let page = browser.drawn(cx, "page");
    assert!(
        f32::from(page.top()) < card_top,
        "expected page top {:?} < {card_top}",
        page.top()
    );

    browser
        .visual(cx)
        .simulate_mouse_move(point(px(240.0), px(2.0)), None, Modifiers::none());
    motion_clock::advance(crate::sidebar::tab_strip::PEEK_IN);
    browser.redraw(cx);

    let strip_over_page = point(
        page.left() + px(120.0),
        px((f32::from(page.top()) + card_top) / 2.0),
    );
    cx.in_window(browser.handle.into(), |_, window, _| {
        let scene = window.rendered_scene().flatten_groups();
        let native = scene
            .attached_native_views()
            .next()
            .expect("the native page");
        let at = strip_over_page.scale(window.scale_factor());
        assert!(
            scene.quads.iter().any(|quad| {
                quad.order > native.order
                    && quad.bounds.contains(&at)
                    && quad.content_mask.bounds.contains(&at)
            }),
            "the peeked top strip and its backdrop must paint above the native page at {at:?}"
        );
    });
    assert!(
        cx.hit_test_native_view(browser.handle.into(), strip_over_page)
            .is_none(),
        "the native page at {strip_over_page:?} covered the lower half of the peeked top strip"
    );

    let second_chip = browser.drawn(
        cx,
        super::support::id_selector("strip-tab", second.as_str()),
    );
    let click_at = point(
        second_chip.center().x,
        px(card_top - 4.0).min(second_chip.bottom() - px(2.0)),
    );
    assert!(
        click_at.y > page.top(),
        "expected click point {:?} to overlap the native page starting at {:?}",
        click_at,
        page.top()
    );
    assert!(
        cx.hit_test_native_view(browser.handle.into(), click_at)
            .is_none(),
        "clicking the lower half of a peeked tab at {click_at:?} hit the native page"
    );
    if page_slots {
        let holes = browser.host.measured_page_holes_for(&tab);
        assert!(
            !holes.is_empty(),
            "expected page holes covering the overlapped strip and slid toolbar"
        );
    }
    crate::sidebar::tab_strip::reset_peek(&browser.window);
}

#[gpui::test]
fn peeked_hidden_strip_stays_above_page_with_collapsed_toolbar_zero_frame(cx: &mut TestAppContext) {
    assert_peeked_hidden_strip_above_page(
        cx,
        SettingsPatch::new()
            .set("autoHideTabs", true)
            .set("pageFrameZeroWhenTabsHidden", true)
            .set("hideToolbarWhileScrolling", true),
        true,
        false,
    );
}

#[gpui::test]
fn peeked_hidden_strip_stays_above_page_with_collapsed_toolbar_framed(cx: &mut TestAppContext) {
    assert_peeked_hidden_strip_above_page(
        cx,
        SettingsPatch::new()
            .set("autoHideTabs", true)
            .set("pageFrameZeroWhenTabsHidden", false)
            .set("hideToolbarWhileScrolling", true),
        true,
        false,
    );
}

#[gpui::test]
fn peeked_hidden_strip_stays_above_page_in_minimalism_zero_frame(cx: &mut TestAppContext) {
    assert_peeked_hidden_strip_above_page(
        cx,
        SettingsPatch::new()
            .set("autoHideTabs", true)
            .set("pageFrameZeroWhenTabsHidden", true)
            .set("minimalismMode", true),
        false,
        false,
    );
}

#[gpui::test]
fn peeked_hidden_strip_stays_above_page_in_minimalism_framed(cx: &mut TestAppContext) {
    assert_peeked_hidden_strip_above_page(
        cx,
        SettingsPatch::new()
            .set("autoHideTabs", true)
            .set("pageFrameZeroWhenTabsHidden", false)
            .set("minimalismMode", true),
        false,
        false,
    );
}

#[gpui::test]
fn peeked_hidden_strip_stays_above_page_with_compact_toolbar_zero_frame(cx: &mut TestAppContext) {
    assert_peeked_hidden_strip_above_page(
        cx,
        SettingsPatch::new()
            .set("autoHideTabs", true)
            .set("pageFrameZeroWhenTabsHidden", true)
            .set("compactToolbar", true),
        false,
        true,
    );
}

#[gpui::test]
fn floating_incognito_badge_slides_below_a_peeked_hidden_strip(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = Browser::open_kind(cx, state::windows::WindowKind::Incognito, |_| {});
    browser.set_tab_layout(cx, TabLayout::Top);
    browser.patch(
        cx,
        SettingsPatch::new()
            .set("autoHideTabs", true)
            .set("pageFrameZeroWhenTabsHidden", true)
            .set("minimalismMode", true),
    );
    browser.update(cx, |view, _, _| view.snap_dock(0.0));
    browser.redraw(cx);
    let resting = browser.drawn(cx, "side-hidden-incognito");
    assert!(resting.top() < px(theme::layout::tab_strip::CARD_TOP));

    browser
        .visual(cx)
        .simulate_mouse_move(point(px(240.0), px(2.0)), None, Modifiers::none());
    motion_clock::advance(crate::sidebar::tab_strip::PEEK_IN);
    browser.redraw(cx);

    let slid = browser.drawn(cx, "side-hidden-incognito");
    assert!(
        slid.top() >= px(theme::layout::tab_strip::CARD_TOP),
        "floating incognito badge at {:?} overlapped the peeked strip",
        slid.top()
    );
    crate::sidebar::tab_strip::reset_peek(&browser.window);
}
