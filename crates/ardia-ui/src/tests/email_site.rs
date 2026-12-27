use ardia_state::omnibox::suggest::Suggestion;
use gpui::{ClipboardItem, TestAppContext};

use super::support::{Browser, profile_of};
use crate::mock::HostCall;
use crate::omnibox::labels::{destination_label, suggestion_labels};

const EMAIL: &str = "haroon@jamil.no";

fn paste_into_the_bar(browser: &Browser, cx: &mut TestAppContext, text: &str) {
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

#[gpui::test]
fn a_pasted_custom_domain_email_keeps_its_text_and_enter_opens_the_site(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    paste_into_the_bar(&browser, cx, EMAIL);
    let engine = browser
        .state()
        .default_search_engine(&profile_of(&browser))
        .name;
    let (field, completion, rows) = browser.view(cx, |view| {
        (
            view.panel.field_text(),
            view.panel.shown_completion().to_owned(),
            view.panel.result.items.clone(),
        )
    });
    assert_eq!(field, EMAIL);
    assert_eq!(completion, "");
    assert!(
        matches!(&rows[0], Suggestion::Page { url, tab_id: None, .. } if url == "https://jamil.no"),
        "{rows:?}"
    );
    assert_eq!(suggestion_labels(&rows[0]), ("jamil.no".to_owned(), None));
    assert_eq!(destination_label(rows.first()), "Go");
    assert!(
        matches!(&rows[1], Suggestion::Search { query, suggested: false, .. } if query == EMAIL),
        "{rows:?}"
    );
    assert_eq!(suggestion_labels(&rows[1]), (EMAIL.to_owned(), None));
    assert_eq!(destination_label(rows.get(1)), engine);

    browser.keys(cx, "enter");
    let navigations = navigated_to(&browser, &tab);
    assert_eq!(
        navigations.last().map(String::as_str),
        Some("https://jamil.no"),
        "{navigations:?}"
    );
    assert!(navigations.iter().all(|url| !url.contains('@')));
}

#[gpui::test]
fn the_second_row_and_verbatim_search_look_up_the_email(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    paste_into_the_bar(&browser, cx, EMAIL);
    browser.keys(cx, "down enter");
    let searched = navigated_to(&browser, &tab);
    assert!(
        searched.last().is_some_and(
            |url| url.contains("haroon%40jamil.no") && !url.starts_with("https://jamil.no")
        ),
        "{searched:?}"
    );

    let other = browser.new_tab(cx, "https://example.org/");
    paste_into_the_bar(&browser, cx, EMAIL);
    cx.simulate_keystrokes(browser.handle.into(), "shift-cmd-enter");
    cx.run_until_parked();
    let verbatim = navigated_to(&browser, &other);
    assert!(
        verbatim
            .last()
            .is_some_and(|url| url.contains("haroon%40jamil.no")),
        "{verbatim:?}"
    );
}

#[gpui::test]
fn a_pasted_webmail_address_stays_a_search(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    paste_into_the_bar(&browser, cx, "haroon@gmail.com");
    let rows = browser.view(cx, |view| view.panel.result.items.clone());
    assert!(
        matches!(&rows[0], Suggestion::Search { query, .. } if query == "haroon@gmail.com"),
        "{rows:?}"
    );
    browser.keys(cx, "enter");
    let navigations = navigated_to(&browser, &tab);
    assert!(
        navigations
            .last()
            .is_some_and(|url| url.contains("haroon%40gmail.com")),
        "{navigations:?}"
    );
}
