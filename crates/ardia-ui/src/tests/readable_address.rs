use gpui::TestAppContext;

use super::support::Browser;
use crate::mock::HostCall;

const STORED: &str = "https://xn--blbr-roah.dk/opskrifter?side=2";
const READABLE: &str = "https://blåbær.dk/opskrifter?side=2";
const LOOKALIKE: &str = "https://xn--ggle-graa.com/login";

fn field(browser: &Browser, cx: &mut TestAppContext) -> (String, std::ops::Range<usize>) {
    let input = browser.view(cx, |view| view.panel.input.clone());
    cx.read(|cx| {
        let input = input.read(cx);
        (input.text().to_owned(), input.selection())
    })
}

fn copied(cx: &mut TestAppContext) -> Option<String> {
    let text = cx.read_from_clipboard().and_then(|item| item.text());
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(String::new()));
    text
}

fn opened(browser: &Browser) -> Vec<String> {
    let calls = browser.host.calls().into_iter();
    calls
        .filter_map(|call| match call {
            HostCall::Navigate { input, .. } => Some(input),
            _ => None,
        })
        .collect()
}

fn on(cx: &mut TestAppContext, url: &str, placement: &str, bar: &str) -> Browser {
    let browser = Browser::open(cx);
    let patch = ardia_state::settings::SettingsPatch::new()
        .set("commandBarPlacement", placement)
        .set("addressBar", bar);
    browser.patch(cx, patch);
    browser.new_tab(cx, url);
    browser
}

const PLACES: [(&str, &str); 3] = [
    ("centred", "toolbar"),
    ("field", "toolbar"),
    ("field", "sidebar"),
];

#[gpui::test]
fn editing_an_address_shows_its_letters_and_copies_the_stored_one(cx: &mut TestAppContext) {
    for (placement, bar) in PLACES {
        let browser = on(cx, STORED, placement, bar);
        browser.keys(cx, "cmd-l");
        let whole = 0..READABLE.len();
        assert_eq!(field(&browser, cx), (READABLE.to_owned(), whole));
        browser.keys(cx, "cmd-c");
        assert_eq!(copied(cx).as_deref(), Some(STORED), "{placement} {bar}");
        browser.keys(cx, "escape");
        assert_eq!(
            browser.state().tab(browser.active().as_str()).unwrap().url,
            STORED
        );
    }
}

fn pick(browser: &Browser, cx: &mut TestAppContext, item: &str) {
    let input = browser.view(cx, |view| view.panel.input.clone());
    browser.update(cx, |_, window, cx| {
        input.update(cx, |input, cx| input.run_menu_item(item, &[], window, cx));
    });
}

#[gpui::test]
fn the_menu_copies_the_stored_address_too(cx: &mut TestAppContext) {
    use crate::primitives::text_editing::menu_ids;
    for (placement, bar) in PLACES {
        let browser = on(cx, STORED, placement, bar);
        browser.keys(cx, "cmd-l");
        pick(&browser, cx, menu_ids::COPY);
        assert_eq!(copied(cx).as_deref(), Some(STORED), "{placement} {bar}");
        browser.keys(cx, "shift-left");
        pick(&browser, cx, menu_ids::COPY);
        let part = READABLE.strip_suffix('2');
        assert_eq!(copied(cx).as_deref(), part, "a part is copied as shown");
        pick(&browser, cx, menu_ids::SELECT_ALL);
        pick(&browser, cx, menu_ids::CUT);
        assert_eq!(copied(cx).as_deref(), Some(STORED), "{placement} {bar}");
        assert_eq!(field(&browser, cx).0, "");
    }
}

#[gpui::test]
fn an_address_pasted_into_a_site_search_is_searched_as_pasted(cx: &mut TestAppContext) {
    use ardia_state::omnibox::site_search::{ScopeKind, SearchScope};
    use ardia_state::omnibox::suggest::Suggestion;
    let browser = on(cx, STORED, "field", "toolbar");
    browser.keys(cx, "cmd-l");
    browser.update(cx, |view, _, _| {
        view.panel.scope = Some(SearchScope {
            kind: ScopeKind::Site,
            name: "Notes".into(),
            host: "notes.example".into(),
            url: "https://notes.example/search?q=%s".into(),
            engine_id: None,
            provider_id: None,
            custom_site_id: None,
            brand_color: None,
        });
    });
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(READABLE.to_owned()));
    browser.keys(cx, "cmd-v");
    assert_eq!(copied(cx).as_deref(), Some(READABLE));
    assert_eq!(field(&browser, cx).0, READABLE);
    let searched = browser.view(cx, |view| {
        let items = view.panel.result.items.iter();
        items
            .filter_map(|item| match item {
                Suggestion::Search { query, .. } => Some(query.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(searched.first().map(String::as_str), Some(READABLE));
    pick(
        &browser,
        cx,
        crate::primitives::text_editing::menu_ids::SELECT_ALL,
    );
    browser.keys(cx, "cmd-c");
    assert_eq!(copied(cx).as_deref(), Some(READABLE), "their own text");
}

#[gpui::test]
fn a_draft_in_a_new_tab_is_copied_as_it_was_typed(cx: &mut TestAppContext) {
    use crate::primitives::text_editing::menu_ids;
    let browser = on(cx, STORED, "field", "toolbar");
    let page = browser.active();
    let draft = browser.new_tab(cx, "");
    browser.typed(cx, READABLE);
    assert_eq!(field(&browser, cx).0, READABLE);
    browser.activate_tab(cx, &page);
    cx.run_until_parked();
    browser.keys(cx, "cmd-l");
    browser.keys(cx, "cmd-c");
    assert_eq!(copied(cx).as_deref(), Some(STORED));
    browser.keys(cx, "escape");
    browser.activate_tab(cx, &draft);
    cx.run_until_parked();
    assert_eq!(field(&browser, cx).0, READABLE, "the draft is back");
    pick(&browser, cx, menu_ids::SELECT_ALL);
    pick(&browser, cx, menu_ids::COPY);
    assert_eq!(copied(cx).as_deref(), Some(READABLE));
}

#[test]
fn saved_passwords_are_found_by_the_name_they_show() {
    use crate::settings::{data::SavedPassword, subpages::PasswordRow};
    let row = |origin: &str| {
        PasswordRow::new(SavedPassword {
            origin: origin.to_owned(),
            username: "Ida".to_owned(),
        })
    };
    let site = row("https://xn--blbr-roah.dk:8443");
    for wanted in [
        "blåbær",
        "blåbær.dk:8443",
        "xn--blbr",
        "https://",
        "ida",
        "",
    ] {
        assert!(site.matches(wanted), "{wanted}");
    }
    assert!(!site.matches("google"));
    let lookalike = row("https://xn--ggle-graa.com:8443");
    assert!(lookalike.matches("xn--ggle") && !lookalike.matches("gøøgle"));
}

#[gpui::test]
fn enter_on_an_untouched_address_opens_the_stored_one(cx: &mut TestAppContext) {
    for (placement, bar) in PLACES {
        let browser = on(cx, STORED, placement, bar);
        let before = opened(&browser).len();
        browser.keys(cx, "cmd-l");
        browser.keys(cx, "enter");
        assert_eq!(
            opened(&browser)[before..],
            [STORED.to_owned()],
            "{placement} {bar}"
        );
    }
}

#[gpui::test]
fn a_changed_address_still_leads_to_the_same_site(cx: &mut TestAppContext) {
    let browser = on(cx, STORED, "field", "toolbar");
    let before = opened(&browser).len();
    browser.keys(cx, "cmd-l");
    browser.keys(cx, "right backspace");
    browser.typed(cx, "3");
    assert_eq!(field(&browser, cx).0, "https://blåbær.dk/opskrifter?side=3");
    browser.keys(cx, "enter");
    let last = opened(&browser)[before..]
        .last()
        .cloned()
        .expect("a page opens");
    let page = ardia_state::omnibox::readable::readable_url(&last);
    assert_eq!(page, READABLE.replace('2', "3"));
}

#[gpui::test]
fn a_lookalike_stays_encoded_while_it_is_edited(cx: &mut TestAppContext) {
    for (placement, bar) in PLACES {
        let browser = on(cx, LOOKALIKE, placement, bar);
        browser.keys(cx, "cmd-l");
        assert_eq!(field(&browser, cx).0, LOOKALIKE, "{placement} {bar}");
        browser.keys(cx, "cmd-c");
        assert_eq!(copied(cx).as_deref(), Some(LOOKALIKE));
    }
}

#[test]
fn labels_without_a_title_show_the_letters_and_encode_lookalikes() {
    use crate::bookmarks_bar::fit::link_title;
    use crate::content::developer_bar::shown_url;
    use crate::settings::data::host_label;
    use crate::site::model::host_or_origin;
    assert_eq!(link_title(STORED, None), "blåbær.dk");
    assert_eq!(host_label(STORED), "blåbær.dk");
    assert_eq!(host_or_origin("https://xn--blbr-roah.dk"), "blåbær.dk");
    assert_eq!(shown_url(STORED), READABLE);
    for shown in [
        link_title(LOOKALIKE, None),
        host_label(LOOKALIKE),
        host_or_origin(LOOKALIKE),
    ] {
        assert_eq!(shown, "xn--ggle-graa.com");
    }
    assert_eq!(shown_url(LOOKALIKE), LOOKALIKE);
    assert_eq!(
        host_label("https://xn--ggle-graa.com:8443"),
        "xn--ggle-graa.com:8443"
    );
    assert_eq!(
        host_label("https://xn--blbr-roah.dk:8443"),
        "blåbær.dk:8443"
    );
}
