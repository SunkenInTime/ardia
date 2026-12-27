use gpui::TestAppContext;

use super::support::Browser;
use crate::sidebar::tab_switcher;

fn browser_with_tabs(cx: &mut TestAppContext) -> Browser {
    let browser = Browser::open(cx);
    browser.act(
        cx,
        ardia_state::Action::UpdateSettings {
            patch: ardia_state::settings::SettingsPatch::new().set("tabSwitcherOrder", "inOrder"),
            from_sync: false,
        },
    );
    for i in 0..4 {
        browser.new_tab(cx, &format!("https://site{i}.example/"));
    }
    browser
}

fn is_open(browser: &Browser) -> bool {
    tab_switcher::is_open(browser.window.as_str())
}

fn step(browser: &Browser, cx: &mut TestAppContext) {
    browser.update(cx, |view, window, cx| {
        view.run_command("tabSwitcher", window, cx)
    });
    cx.run_until_parked();
}

fn press_ctrl(browser: &Browser, cx: &mut TestAppContext) {
    browser.host.hold_switcher_keys(true);
    let mut visual = browser.visual(cx);
    visual.simulate_modifiers_change(gpui::Modifiers::control());
    visual.run_until_parked();
}

fn let_go(browser: &Browser, cx: &mut TestAppContext) {
    press_ctrl(browser, cx);
    browser.host.hold_switcher_keys(false);
    let mut visual = browser.visual(cx);
    visual.simulate_modifiers_change(gpui::Modifiers::none());
    visual.run_until_parked();
}

fn picked_by(cx: &mut TestAppContext, steps: usize) -> usize {
    let browser = browser_with_tabs(cx);
    for _ in 0..steps {
        step(&browser, cx);
    }
    let_go(&browser, cx);
    assert!(!is_open(&browser));
    slot(&browser)
}

fn slot(browser: &Browser) -> usize {
    let active = browser.active();
    browser
        .state()
        .view_tabs(browser.window.as_str(), None)
        .iter()
        .position(|tab| tab.id == active)
        .expect("the active tab is in the strip")
}

#[gpui::test]
fn every_split_of_queued_steps_around_the_release_picks_the_same_tab(cx: &mut TestAppContext) {
    for steps in 1..=3 {
        let expected = picked_by(cx, steps);
        for before in 1..=steps {
            let browser = browser_with_tabs(cx);
            for _ in 0..before {
                step(&browser, cx);
            }
            browser.host.queue_switcher_keys(steps - before);
            let_go(&browser, cx);
            assert_eq!(
                is_open(&browser),
                before < steps,
                "{before} of {steps}: a step pressed before the release still has to run"
            );
            for left in (0..steps - before).rev() {
                step(&browser, cx);
                browser.host.queue_switcher_keys(left);
                cx.run_until_parked();
            }
            assert!(!is_open(&browser), "{before} of {steps}: it closes");
            assert_eq!(slot(&browser), expected, "{before} of {steps}");
        }
    }
}

#[gpui::test]
fn a_switcher_opened_after_the_release_waits_only_for_steps_already_pressed(
    cx: &mut TestAppContext,
) {
    let expected = picked_by(cx, 2);
    let browser = browser_with_tabs(cx);
    browser.host.close_menu(true);
    cx.run_until_parked();
    browser.host.queue_switcher_keys(1);
    step(&browser, cx);
    assert!(is_open(&browser), "a second step is still queued");
    step(&browser, cx);
    browser.host.queue_switcher_keys(0);
    cx.run_until_parked();
    assert!(!is_open(&browser), "no release is left to close it");
    assert_eq!(slot(&browser), expected);
}

#[gpui::test]
fn queued_keys_running_out_leaves_a_held_switcher_open(cx: &mut TestAppContext) {
    let browser = browser_with_tabs(cx);
    step(&browser, cx);
    browser.host.queue_switcher_keys(0);
    cx.run_until_parked();
    assert!(is_open(&browser), "Ctrl is still down");
}

#[gpui::test]
fn pressing_ctrl_again_before_the_queued_steps_ran_keeps_the_switcher_open(
    cx: &mut TestAppContext,
) {
    let browser = browser_with_tabs(cx);
    step(&browser, cx);
    browser.host.queue_switcher_keys(1);
    let_go(&browser, cx);
    assert!(is_open(&browser), "a step pressed before the release waits");
    press_ctrl(&browser, cx);
    step(&browser, cx);
    browser.host.queue_switcher_keys(0);
    cx.run_until_parked();
    assert!(is_open(&browser), "Ctrl is down again");
    let_go(&browser, cx);
    assert!(!is_open(&browser), "the second release closes it");
}
