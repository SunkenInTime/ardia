use ardia_state::Action;
use gpui::{ClipboardItem, TestAppContext};

use super::support::Browser;
use crate::mock::HostCall;
use crate::omnibox::PanelMsg;

const CURRENT: &str = "https://example.com/a/current/page/that/is/long/enough";
const VISITED: &str = "https://github.com/ardia-browser/ardia/issues/2364";
const PASTED: &str = "https://github.com/ardia-browser/ardia/issues/23";

fn on_a_long_page_with_a_visited_issue(cx: &mut TestAppContext) -> Browser {
    let browser = Browser::open(cx);
    let profile = browser
        .state()
        .window(browser.window.as_str())
        .map(|w| w.profile_id.clone())
        .expect("a profile");
    browser.act(
        cx,
        Action::RecordVisit {
            profile,
            url: VISITED.into(),
            title: "when i paste a url and search enter it is changing the url".into(),
            favicon: None,
        },
    );
    browser.new_tab(cx, CURRENT);
    browser
}

fn paste_over_the_selected_address(browser: &Browser, cx: &mut TestAppContext, text: &str) {
    browser.keys(cx, "cmd-l");
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    browser.keys(cx, "cmd-v");
}

fn navigated_to(browser: &Browser, tab: &ardia_state::TabId) -> Vec<String> {
    browser
        .host
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            HostCall::Navigate { tab: t, input, .. } if t == *tab => Some(input),
            _ => None,
        })
        .collect()
}

fn hover_rows(browser: &Browser, cx: &mut TestAppContext) {
    browser
        .handle
        .update(cx, |view, window, cx| {
            view.panel_msg(PanelMsg::RowsHovered(true), window, cx)
        })
        .expect("the window is open");
    cx.run_until_parked();
}

#[gpui::test]
fn a_link_pasted_over_a_longer_selected_address_opens_exactly_that_link(cx: &mut TestAppContext) {
    let browser = on_a_long_page_with_a_visited_issue(cx);
    let tab = browser.active();
    assert!(PASTED.len() < CURRENT.len() && VISITED.starts_with(PASTED));
    paste_over_the_selected_address(&browser, cx, PASTED);
    let (field, completion) = browser.view(cx, |view| {
        (
            view.panel.field_text(),
            view.panel.shown_completion().to_owned(),
        )
    });
    assert_eq!(completion, "");
    assert_eq!(field, PASTED);

    browser.keys(cx, "enter");
    let navigations = navigated_to(&browser, &tab);
    assert_eq!(
        navigations.last().map(String::as_str),
        Some(PASTED),
        "{navigations:?}"
    );
}

#[gpui::test]
fn a_link_pasted_over_the_identical_selected_address_is_not_completed(cx: &mut TestAppContext) {
    let browser = on_a_long_page_with_a_visited_issue(cx);
    browser.new_tab(cx, PASTED);
    let tab = browser.active();
    paste_over_the_selected_address(&browser, cx, PASTED);
    let (field, completion) = browser.view(cx, |view| {
        (
            view.panel.field_text(),
            view.panel.shown_completion().to_owned(),
        )
    });
    assert_eq!(completion, "");
    assert_eq!(field, PASTED);

    browser.keys(cx, "enter");
    let navigations = navigated_to(&browser, &tab);
    assert_eq!(
        navigations.last().map(String::as_str),
        Some(PASTED),
        "{navigations:?}"
    );
}

#[gpui::test]
fn one_character_typed_over_the_selected_address_still_completes_inline(cx: &mut TestAppContext) {
    let browser = on_a_long_page_with_a_visited_issue(cx);
    browser.keys(cx, "cmd-l");
    browser.typed(cx, "g");
    let completion = browser.view(cx, |view| view.panel.shown_completion().to_owned());
    assert_eq!(completion, "ithub.com");
}

#[gpui::test]
fn a_link_pasted_over_the_same_typed_link_is_not_completed_while_the_pointer_is_over_the_list(
    cx: &mut TestAppContext,
) {
    let browser = on_a_long_page_with_a_visited_issue(cx);
    let tab = browser.active();
    browser.keys(cx, "cmd-l");
    browser.typed(cx, PASTED);
    let typed_completion = browser.view(cx, |view| view.panel.shown_completion().to_owned());
    assert_eq!(typed_completion, VISITED.strip_prefix(PASTED).unwrap());

    hover_rows(&browser, cx);
    browser.keys(cx, "cmd-a");
    cx.write_to_clipboard(ClipboardItem::new_string(PASTED.to_owned()));
    browser.keys(cx, "cmd-v");
    let (field, completion) = browser.view(cx, |view| {
        (
            view.panel.field_text(),
            view.panel.shown_completion().to_owned(),
        )
    });
    assert_eq!(completion, "");
    assert_eq!(field, PASTED);

    browser.keys(cx, "enter");
    let navigations = navigated_to(&browser, &tab);
    assert_eq!(
        navigations.last().map(String::as_str),
        Some(PASTED),
        "{navigations:?}"
    );
}
