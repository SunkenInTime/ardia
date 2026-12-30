use gpui::{AppContext as _, TestAppContext, px, size};
use state::windows::WindowKind;

use super::motion_check::visual;
use super::support::{Browser, SteppedClock};
use crate::ntp::incognito_eyes::REST;

const EYES: &str = "ntp-incognito-eyes";
const LOGO: &str = "ntp-mark";
const BAR: &str = "command-panel";
const HEADING: [&str; 3] = [
    "ntp-incognito-icon",
    "ntp-incognito-title",
    "ntp-incognito-blurb",
];

fn page(cx: &mut TestAppContext, kind: WindowKind) -> Browser {
    let browser = Browser::open_kind(cx, kind, |_| {});
    browser.keys(cx, "cmd-t");
    browser.redraw(cx);
    browser
}

#[gpui::test]
fn incognito_defaults_to_only_the_eyes_and_a_centred_box(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = page(cx, WindowKind::Incognito);
    let bar = browser.bounds(cx, BAR).expect("the box");
    let eyes = browser.bounds(cx, EYES).expect("the eyes");
    let whole = browser.bounds(cx, "new-tab-page").expect("the page");
    assert!((bar.center().x - whole.center().x).abs() <= px(1.));
    assert!((bar.center().y - whole.center().y).abs() <= px(1.));
    assert_eq!(eyes.size.width, px(crate::ntp::MARK_SIZE));
    assert!((eyes.bottom() - bar.top()).abs() <= px(1.));
    assert!(browser.bounds(cx, LOGO).is_none());
    assert!(
        HEADING
            .iter()
            .all(|part| browser.bounds(cx, part).is_none())
    );

    browser.typed(cx, "site");
    crate::sidebar::motion_clock::advance(std::time::Duration::from_secs(1));
    browser.redraw(cx);
    let typed = browser.bounds(cx, BAR).expect("the box");
    let window = visual(&browser, cx).update(|window, _| window.viewport_size());
    assert_eq!(typed.top(), bar.top());
    assert!(browser.bounds(cx, "suggestion-0").is_some());
    assert!(typed.bottom() <= window.height);
    browser.keys(cx, "cmd-a backspace");

    crate::sidebar::motion_clock::advance(std::time::Duration::from_secs(1));
    browser.redraw(cx);
    assert_eq!(browser.bounds(cx, BAR), Some(bar));
    assert_eq!(browser.bounds(cx, EYES), Some(eyes));
}

#[gpui::test]
fn rock_mode_leaves_other_windows_alone(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = page(cx, WindowKind::Main);
    assert!(browser.bounds(cx, LOGO).is_some());
    assert!(browser.bounds(cx, EYES).is_none());
}

#[gpui::test]
fn short_windows_keep_the_incognito_heading_until_the_eyes_fit(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = page(cx, WindowKind::Incognito);
    let mut fitted = Vec::new();
    for height in (240..=480).step_by(10) {
        visual(&browser, cx).simulate_resize(size(px(800.), px(height as f32)));
        browser.redraw(cx);
        let eyes = browser.bounds(cx, EYES).is_some();
        for part in HEADING {
            assert_eq!(browser.bounds(cx, part).is_none(), eyes, "{part}, {height}");
        }
        assert!(!(eyes && browser.bounds(cx, LOGO).is_some()), "{height}");
        fitted.push(eyes);
    }
    assert!(!fitted[0] && fitted[fitted.len() - 1]);
    assert!(fitted.is_sorted(), "{fitted:?}");
    assert!(browser.bounds(cx, EYES).is_some());
}

fn drawing_asks_for_another_frame(browser: &Browser, cx: &mut TestAppContext) -> bool {
    cx.update_window(browser.handle.into(), |_, window, cx| {
        let queued = window.pending_frame_demand().next_frame_callbacks;
        window.refresh();
        window.draw(cx);
        window.pending_frame_demand().next_frame_callbacks > queued
    })
    .expect("the window draws")
}

#[gpui::test]
fn the_eyes_stop_asking_for_frames_once_the_brow_is_up(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let browser = page(cx, WindowKind::Incognito);
    assert!(drawing_asks_for_another_frame(&browser, cx));
    crate::sidebar::motion_clock::advance(std::time::Duration::from_secs_f64(REST));
    browser.redraw(cx);
    assert!(!drawing_asks_for_another_frame(&browser, cx));
    assert!(browser.bounds(cx, EYES).is_some());
}
