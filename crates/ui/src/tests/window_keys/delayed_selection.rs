use gpui::{AnyWindowHandle, TestAppContext};

use super::{Browser, Little, chord, find_focused, find_of};
use crate::UiHost;
use crate::window::close_question::CloseQuestion;

#[gpui::test]
fn a_late_selection_never_undoes_newer_input_or_reclaims_focus(cx: &mut TestAppContext) {
    for little in [false, true] {
        for first in ["escape", "type", "cmd-l", "cmd-f", "alt-cmd-f", "cmd-e"] {
            for next in ["", "cmd-l", "cmd-f", "escape"] {
                if first == "escape" && next == "escape" {
                    continue;
                }
                let (host, handle, tab): (_, AnyWindowHandle, _) = if little {
                    let l = Little::open(cx);
                    (l.host.clone(), l.handle.into(), l.tab())
                } else {
                    let b = Browser::open(cx);
                    (b.host.clone(), b.handle.into(), b.active())
                };
                let press = |cx: &mut TestAppContext, key: &str| {
                    match key {
                        "" => return,
                        "type" => cx.simulate_input(handle, "newer"),
                        _ => cx.simulate_keystrokes(handle, &chord(key)),
                    }
                    cx.run_until_parked();
                };
                let current = |cx: &mut TestAppContext| {
                    let state = host.store().snapshot();
                    let find = state.tab(tab.as_str()).unwrap().live.find.clone();
                    let focus = handle
                        .update(cx, |_, window, cx| window.focused(cx))
                        .unwrap();
                    (find, focus)
                };
                press(cx, "cmd-f");
                assert!(current(cx).0.open);
                let older = host.hold_next_find_selection();
                press(cx, "cmd-e");
                host.set_live_selection(tab.clone(), "second selection");
                press(cx, first);
                match first {
                    "escape" => assert!(!current(cx).0.open),
                    "type" => assert_eq!(current(cx).0.query, "newer"),
                    "cmd-e" => assert_eq!(current(cx).0.query, "second selection"),
                    _ => {}
                }
                press(cx, next);
                let before = current(cx);
                let _ = older.send(Some("obsolete".into()));
                cx.run_until_parked();
                assert_eq!(current(cx), before, "little={little}, {first}, {next}");
                handle
                    .update(cx, |_, window, _| window.remove_window())
                    .unwrap();
                cx.run_until_parked();
            }
        }
    }
}

#[gpui::test]
fn a_reply_cannot_take_focus_back_from_the_page_while_find_stays_open(cx: &mut TestAppContext) {
    let b = Browser::open(cx);
    let tab = b.active();
    b.keys(cx, "cmd-f");
    let selection = b.host.hold_next_find_selection();
    b.keys(cx, "cmd-e");
    assert!(find_focused(&b, cx));
    b.update(cx, |view, window, cx| view.refocus_page(window, cx));
    cx.run_until_parked();
    assert!(!find_focused(&b, cx));
    let before = find_of(&b, &tab);
    assert!(before.open);
    selection.send(Some("obsolete".into())).unwrap();
    cx.run_until_parked();
    assert!(!find_focused(&b, cx));
    assert_eq!(find_of(&b, &tab), before);
}

#[gpui::test]
fn a_pending_selection_respects_the_close_question_in_a_page_and_a_peek(cx: &mut TestAppContext) {
    for peek in [false, true] {
        for prompt in [false, true] {
            let b = Browser::open(cx);
            let page = b.active();
            let tab = if peek {
                b.open_peek(cx, "https://peek.example/", Some(page.clone()));
                b.open_peek_fully(cx);
                b.state()
                    .shown_peek(b.window.as_str())
                    .unwrap()
                    .tab_id
                    .clone()
            } else {
                page.clone()
            };
            let selection = b.host.hold_next_find_selection();
            b.keys(cx, "cmd-e");
            if prompt {
                b.update(cx, |view, _, cx| {
                    view.confirm_close = CloseQuestion::begin(Some(view.window_id.clone()));
                    cx.notify();
                });
                cx.run_until_parked();
            }
            selection.send(Some("chosen".into())).unwrap();
            cx.run_until_parked();
            assert_eq!(find_of(&b, &tab).open, !prompt);
            if !prompt {
                assert_eq!(find_of(&b, &tab).query, "chosen");
            }
            assert_eq!(CloseQuestion::is_open(&b.window), prompt);
            b.keys(cx, "escape");
            assert!(!CloseQuestion::is_open(&b.window));
            assert!(!find_of(&b, &tab).open);
            assert!(!find_of(&b, &page).open);
            assert_eq!(b.state().shown_peek(b.window.as_str()).is_some(), peek);
            b.remove_window(cx);
        }
    }
}
