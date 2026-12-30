use std::rc::Rc;
use std::sync::Arc;

use gpui::{TestAppContext, VisualTestContext};
use parking_lot::Mutex;
use state::Action;
use state::commands::Command;
use state::omnibox::suggest::Suggestion;
use state::splits::SplitSide;
use state::windows::WindowKind;

use super::support::{Browser, OpenWindow};
use crate::keybindings::page_keyboard::page_lost_keyboard;
use crate::keybindings::plugins::{
    CHORD_TIMEOUT, PluginBinding, PluginKeymapRegistry, set_command_sink,
};
use crate::plugins::commands::PluginCommandRegistry;

const OWNER: &str = "plugin:youtube-summary";
const COMMAND: &str = "youtube-summary.active";
const TITLE: &str = "Summarize to Obsidian";
const ACTION: &str = "plugin:youtube-summary/youtube-summary.active";

type Fired = Arc<Mutex<Vec<(String, String)>>>;

fn listen(cx: &mut TestAppContext) -> Fired {
    let fired: Fired = Arc::default();
    let seen = Arc::clone(&fired);
    cx.update(|cx| {
        set_command_sink(
            Some(Rc::new(
                move |owner: &str, command: &str, _: &mut gpui::App| {
                    seen.lock().push((owner.to_owned(), command.to_owned()));
                    true
                },
            )),
            cx,
        );
        cx.default_global::<PluginCommandRegistry>()
            .set_owner(OWNER, vec![(COMMAND.to_owned(), TITLE.to_owned())]);
    });
    fired
}

fn listed_actions(browser: &Browser, cx: &mut TestAppContext) -> Vec<String> {
    browser.update(cx, |view, _, cx| {
        let mut ids = Vec::new();
        for index in 0..16 {
            view.panel.select(index, cx);
            if let Some(Suggestion::Action { id, .. }) = view.panel.chosen()
                && !ids.contains(id)
            {
                ids.push(id.clone());
            }
        }
        ids
    })
}

fn select_action(browser: &Browser, cx: &mut TestAppContext, wanted: &str) {
    browser.update(cx, |view, _, cx| {
        let found = (0..16).find(|index| {
            view.panel.select(*index, cx);
            matches!(view.panel.chosen(), Some(Suggestion::Action { id, .. }) if id == wanted)
        });
        assert!(found.is_some(), "{wanted} is a row in the command bar");
    });
}

#[gpui::test]
fn a_plugin_command_is_a_command_bar_row_that_runs_the_plugin(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let fired = listen(cx);
    browser.keys(cx, "cmd-t");
    assert!(super::support::bar_open(&browser, cx));
    browser.typed(cx, "summarize to obsidian");
    browser.settle_rows(cx);
    assert!(
        listed_actions(&browser, cx).contains(&ACTION.to_owned()),
        "the plugin's command is offered"
    );
    select_action(&browser, cx, ACTION);
    browser.keys(cx, "enter");
    assert_eq!(
        *fired.lock(),
        vec![(OWNER.to_owned(), COMMAND.to_owned())],
        "choosing the row runs the plugin's command"
    );
}

#[gpui::test]
fn an_empty_split_pane_in_a_private_window_lists_only_private_commands(cx: &mut TestAppContext) {
    let dark_mode = Command::ToggleAdaptiveDarkModeForSite;
    let pinned = Command::TogglePinnedRow;
    let dark_mode_title = dark_mode.spec().command_bar_title(None);
    let pinned_title = pinned.spec().command_bar_title(None);
    for kind in [WindowKind::Main, WindowKind::Incognito] {
        let normal = kind == WindowKind::Main;
        for (query, wanted, allowed, offered) in [
            (TITLE, ACTION, false, normal),
            (TITLE, ACTION, true, true),
            (dark_mode_title.as_str(), dark_mode.id(), false, false),
            (pinned_title.as_str(), pinned.id(), false, normal),
        ] {
            let browser = Browser::open_kind(cx, kind, |_| {});
            listen(cx);
            cx.update(|cx| crate::chrome_slots::allow_private_windows(OWNER, allowed, cx));
            browser.act(
                cx,
                Action::OpenSplitPane {
                    window: browser.window.clone(),
                    side: SplitSide::Right,
                    url: None,
                },
            );
            browser.redraw(cx);
            let empty = browser.active();
            browser.typed(cx, query);
            let is_wanted =
                |item: &Suggestion| matches!(item, Suggestion::Action { id, .. } if id == wanted);
            let (typed, listed) = browser.view(cx, |view| {
                let pane = view.split_empty.panes.get(&empty).expect("the empty pane");
                (pane.typed(), pane.panel.result.items.iter().any(is_wanted))
            });
            assert_eq!(typed, query);
            assert_eq!(listed, offered, "{wanted} in a {kind:?} window");
        }
    }
}

#[gpui::test]
fn a_released_plugin_leaves_no_command_bar_row(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let fired = listen(cx);
    cx.update(|cx| {
        assert_eq!(
            cx.default_global::<PluginCommandRegistry>()
                .unregister_owner(OWNER),
            1
        );
    });
    browser.keys(cx, "cmd-t");
    browser.typed(cx, "summarize to obsidian");
    browser.settle_rows(cx);
    assert!(!listed_actions(&browser, cx).contains(&ACTION.to_owned()));
    cx.update(|cx| assert!(!crate::plugins::commands::run_action(ACTION, false, cx)));
    assert!(fired.lock().is_empty());
}

#[gpui::test]
fn a_plugin_command_row_runs_from_little_ardia_too(cx: &mut TestAppContext) {
    use crate::little_ardia::LittleArdiaWindowView;
    use crate::{OpenWindowTarget, UiHost, open_little_ardia_window};
    let host = crate::mock::MockUiHost::fresh();
    cx.update(crate::bind_global_keybindings);
    let id = host
        .open_window(
            state::windows::WindowKind::LittleArdia,
            Some("https://www.youtube.com/watch?v=1"),
        )
        .expect("a little window");
    let shared: Arc<dyn UiHost> = host;
    let handle = cx
        .update(|cx| {
            open_little_ardia_window(
                shared,
                OpenWindowTarget {
                    window_id: id,
                    ..OpenWindowTarget::default()
                },
                cx,
            )
        })
        .expect("little ardia opens")
        .downcast::<LittleArdiaWindowView>()
        .expect("a little ardia window");
    cx.run_until_parked();
    let fired = listen(cx);
    handle.with_view(cx, |_, window, cx| {
        window.dispatch_action(
            Box::new(crate::keybindings::RunCommand {
                id: ACTION.into(),
                shortcut_modifiers: None,
            }),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(*fired.lock(), vec![(OWNER.to_owned(), COMMAND.to_owned())]);
}

#[gpui::test]
fn safe_mode_hides_and_blocks_plugin_command_rows(cx: &mut TestAppContext) {
    let _browser = Browser::open(cx);
    let fired = listen(cx);
    cx.update(|cx| {
        assert_eq!(crate::plugins::commands::actions(false, cx).len(), 1);
        assert!(crate::chrome_slots::enter_safe_mode(cx));
        assert!(crate::plugins::commands::actions(false, cx).is_empty());
        assert!(!crate::plugins::commands::run_action(ACTION, false, cx));
        assert!(crate::chrome_slots::exit_safe_mode(cx));
        assert!(crate::plugins::commands::run_action(ACTION, false, cx));
    });
    assert_eq!(*fired.lock(), vec![(OWNER.to_owned(), COMMAND.to_owned())]);
}

#[gpui::test]
fn the_open_command_bar_follows_plugins_starting_and_stopping(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    browser.keys(cx, "cmd-t");
    browser.typed(cx, "summarize to obsidian");
    browser.settle_rows(cx);
    assert!(!listed_actions(&browser, cx).contains(&ACTION.to_owned()));
    let fired = listen(cx);
    browser.typed(cx, " ");
    browser.settle_rows(cx);
    assert!(
        listed_actions(&browser, cx).contains(&ACTION.to_owned()),
        "a plugin that starts while the bar is open shows up on the next keystroke"
    );
    cx.update(|cx| {
        cx.default_global::<PluginCommandRegistry>()
            .unregister_owner(OWNER)
    });
    browser.keys(cx, "backspace");
    browser.settle_rows(cx);
    assert!(
        !listed_actions(&browser, cx).contains(&ACTION.to_owned()),
        "a plugin that stops while the bar is open leaves it on the next keystroke"
    );
    assert!(fired.lock().is_empty());
}

#[gpui::test]
fn a_page_losing_the_keyboard_ends_its_chord_and_its_waiting_shortcut(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let fired = listen(cx);
    cx.update(|cx| {
        for keys in ["ctrl-alt-y", "ctrl-alt-y g"] {
            let binding = PluginBinding::new(OWNER, COMMAND, keys).expect("a shortcut");
            let _ = cx
                .default_global::<PluginKeymapRegistry>()
                .register(binding)
                .expect("a free shortcut");
        }
    });
    let mut visual = VisualTestContext::from_window(browser.handle.into(), cx);
    visual.update(|window, _| window.activate_window());
    for (leaves, runs) in [(true, 0), (false, 1)] {
        for next in [Some("g"), None] {
            fired.lock().clear();
            visual.simulate_keystrokes("ctrl-alt-y");
            if leaves {
                page_lost_keyboard();
            }
            if let Some(next) = next {
                visual.simulate_keystrokes(next);
            }
            visual.executor().advance_clock(CHORD_TIMEOUT);
            visual.run_until_parked();
            assert_eq!(fired.lock().len(), runs, "leaves: {leaves}, next: {next:?}");
        }
    }
}
