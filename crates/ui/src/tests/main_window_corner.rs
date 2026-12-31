use gpui::{Bounds, Modifiers, Pixels, TestAppContext, point, px};
use state::downloads::{Download, DownloadState};
use state::model::Orientation;
use state::shortcuts::Platform;
use state::{Action, DownloadId};
use theme::ProfileColor;

use super::support::{Browser, setting};
use crate::host::WindowCorner;
use crate::host_data::ExtensionItem;

const MAC_CORNER: f32 = 16.0;
const MAC_CLAIM_DEPTH: f32 = MAC_CORNER - 3.0;

fn open(cx: &mut TestAppContext, platform: Platform, extensions: bool) -> Browser {
    cx.update(|cx| cx.set_reduce_motion(true));
    Browser::open_on_with(cx, platform, |host| {
        host.set_window_corner(Some(WindowCorner::same(MAC_CORNER)));
        if extensions {
            host.set_extensions(vec![ExtensionItem {
                id: "a".into(),
                name: "Alpha".into(),
                enabled: true,
                pinned: true,
                pinned_index: Some(0),
                has_action: true,
                action_enabled: true,
                ..ExtensionItem::default()
            }]);
        }
    })
}

fn window_width(browser: &Browser, cx: &mut TestAppContext) -> Pixels {
    browser.update(cx, |_, window, _| window.viewport_size().width)
}

fn assert_clear_of_the_corner(
    browser: &Browser,
    cx: &mut TestAppContext,
    selector: &'static str,
    case: &str,
) {
    let width = window_width(browser, cx);
    let corner = Bounds::new(
        point(width - px(MAC_CORNER), px(0.)),
        gpui::size(px(MAC_CORNER), px(MAC_CLAIM_DEPTH)),
    );
    let bounds = browser.drawn(cx, selector);
    assert!(
        !bounds.intersects(&corner),
        "{case}: {selector} at {bounds:?} reaches into the window resize corner {corner:?}"
    );
    assert!(
        bounds.right() <= width && bounds.right() > width - px(60.),
        "{case}: {selector} at {bounds:?} is the trailing control of a {width:?} window"
    );
}

#[gpui::test]
fn the_toolbar_extension_button_stays_clear_of_the_resize_corner(cx: &mut TestAppContext) {
    let browser = open(cx, Platform::Mac, true);
    for compact in [false, true] {
        setting(&browser, cx, "compactToolbar", compact);
        for frame in [0, 4] {
            setting(&browser, cx, "pageFrame", frame);
            browser.redraw(cx);
            assert_clear_of_the_corner(
                &browser,
                cx,
                "toolbar-action:a",
                &format!("page frame {frame}, compact {compact}"),
            );
        }
    }
}

#[gpui::test]
fn the_url_field_button_stays_clear_of_the_resize_corner(cx: &mut TestAppContext) {
    let browser = open(cx, Platform::Mac, false);
    setting(&browser, cx, "addressBarButtons", "always");
    for compact in [false, true] {
        setting(&browser, cx, "compactToolbar", compact);
        for frame in [0, 4] {
            setting(&browser, cx, "pageFrame", frame);
            browser.redraw(cx);
            assert_clear_of_the_corner(
                &browser,
                cx,
                "url-site-controls",
                &format!("page frame {frame}, compact {compact}"),
            );
        }
    }
}

#[gpui::test]
fn the_split_pane_close_button_stays_clear_of_the_resize_corner(cx: &mut TestAppContext) {
    let browser = open(cx, Platform::Mac, false);
    let first = browser.active();
    let second = browser.new_tab(cx, "https://example.com/beside");
    let close = format!("toolbar-pane-close:{second}").leak();
    browser.split_tabs(cx, vec![first, second], Orientation::Horizontal);
    for compact in [false, true] {
        setting(&browser, cx, "compactToolbar", compact);
        for frame in [0, 4] {
            setting(&browser, cx, "pageFrame", frame);
            browser.redraw(cx);
            assert_clear_of_the_corner(
                &browser,
                cx,
                close,
                &format!("split, page frame {frame}, compact {compact}"),
            );
        }
    }
}

#[gpui::test]
fn the_default_page_frame_keeps_the_toolbar_where_it_was(cx: &mut TestAppContext) {
    let browser = open(cx, Platform::Mac, true);
    let width = window_width(&browser, cx);
    let action = browser.drawn(cx, "toolbar-action:a");
    assert_eq!(width - action.right(), px(15.0));
}

#[gpui::test]
fn the_tab_strip_profile_button_stays_clear_of_the_resize_corner(cx: &mut TestAppContext) {
    let browser = open(cx, Platform::Mac, false);
    browser.act(
        cx,
        Action::CreateProfile {
            name: "Work".into(),
            color: Some(ProfileColor::Blue),
            icon: None,
        },
    );
    setting(&browser, cx, "tabLayout", "top");
    browser.redraw(cx);
    assert_clear_of_the_corner(&browser, cx, "profile-indicator", "horizontal tabs");
}

#[gpui::test]
fn the_tab_strip_downloads_button_stays_clear_of_the_resize_corner(cx: &mut TestAppContext) {
    let browser = open(cx, Platform::Mac, false);
    setting(&browser, cx, "tabLayout", "top");
    browser.upsert_download(
        cx,
        Download {
            id: DownloadId::new("a"),
            url: "https://files.example/a".into(),
            filename: "a.zip".into(),
            path: "/nowhere/a.zip".into(),
            state: DownloadState::Finished,
            failure_reason: None,
            paused: false,
            dangerous: None,
            received: 10.0,
            total: 10.0,
            speed: 0.0,
            mime_type: String::new(),
            profile: None,
            off_the_record: None,
            staging: None,
            start_time: Some(1_000.0),
            file: None,
            tab: None,
            extra: Default::default(),
        },
    );
    assert_clear_of_the_corner(&browser, cx, "downloads-button", "horizontal tabs");
}

#[gpui::test]
fn a_press_in_the_toolbar_button_corner_does_not_resize_a_linux_window(cx: &mut TestAppContext) {
    let browser = open(cx, Platform::Linux, true);
    setting(&browser, cx, "windowButtons", "trafficLights");
    setting(&browser, cx, "pageFrame", 0);
    browser.redraw(cx);
    let button = browser.drawn(cx, "toolbar-action:a");
    let mut visual = browser.visual(cx);
    assert!(visual.debug_bounds("resize-edge-top-right").is_some());
    for at in [
        point(button.right() - px(1.), button.top() + px(1.)),
        point(button.left() + px(1.), button.top() + px(1.)),
        point(button.right() - px(1.), button.bottom() - px(1.)),
    ] {
        visual.simulate_click(at, Modifiers::none());
        visual.run_until_parked();
        assert_eq!(
            visual.take_window_resize_edges(),
            Vec::new(),
            "a press at {at:?} on {button:?} resized the window"
        );
    }
}
