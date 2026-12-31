use omnibox::providers::{parse_provider_reply, provider_scope_rows};
use omnibox::{
    Bangs, CustomSearchEngine, SearchEngine, SuggestOptions, Suggestion, SuggestionIndex,
    all_engines, build_suggestions, built_in_engines, engine_by_id, resolve_input,
};

const TYPED: &str = "NLPコロキウム";
const SENT: &str = "NLP%E3%82%B3%E3%83%AD%E3%82%AD%E3%82%A6%E3%83%A0";

fn says_utf8(address: &str) -> bool {
    address
        .split(['?', '&'])
        .any(|pair| pair.eq_ignore_ascii_case("ie=UTF-8"))
}

fn on_google_web_search(address: &str) -> bool {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    rest.starts_with("google.")
        && rest
            .split_once('/')
            .is_some_and(|(_, path)| path.starts_with("search?"))
}

fn return_in_the_command_bar(engine: &SearchEngine) -> String {
    let rows = build_suggestions(
        TYPED,
        &SuggestionIndex::build(Vec::new(), Vec::new()),
        &[],
        &SuggestOptions::new(engine, 0),
    );
    let Some(Suggestion::Search { url, .. }) = rows.items.first() else {
        panic!("Return searches: {:?}", rows.items);
    };
    url.clone()
}

fn added_by_hand(keyword: &str, url: &str) -> CustomSearchEngine {
    CustomSearchEngine {
        id: keyword.into(),
        name: keyword.into(),
        keyword: keyword.into(),
        url: url.into(),
        brand_color: None,
    }
}

#[test]
fn a_google_search_from_the_command_bar_says_its_words_are_utf8() {
    let google = engine_by_id(&built_in_engines(), "google");
    let expected = format!("https://www.google.com/search?q={SENT}&ie=UTF-8");
    assert_eq!(return_in_the_command_bar(&google), expected);
    assert_eq!(resolve_input(TYPED, &google.url), expected);
}

#[test]
fn a_google_engine_added_by_hand_says_its_words_are_utf8() {
    let added = [added_by_hand(
        "gj",
        "https://www.google.co.jp/search?q=%s&hl=ja#top",
    )];
    let engine = engine_by_id(&all_engines(&added, &[], ""), "gj");
    let expected = format!("https://www.google.co.jp/search?q={SENT}&hl=ja&ie=UTF-8#top");
    assert_eq!(return_in_the_command_bar(&engine), expected);
    let bang = Bangs::bundled()
        .with_custom(&added)
        .find(&format!("{TYPED} !gj"))
        .expect("the engine's own bang");
    assert_eq!(bang.url, expected);
}

#[test]
fn a_google_address_with_a_port_says_its_words_are_utf8() {
    for site in ["https://www.google.com:443", "HTTPS://WWW.Google.com:8443"] {
        let added = [added_by_hand("gsite", &format!("{site}/search?q=%s"))];
        let engine = engine_by_id(&all_engines(&added, &[], ""), "gsite");
        let expected = format!("{site}/search?q={SENT}&ie=UTF-8");
        assert_eq!(return_in_the_command_bar(&engine), expected);
        let bang = Bangs::bundled()
            .with_custom(&added)
            .find(&format!("{TYPED} !gsite"))
            .expect("the engine's own bang");
        assert_eq!(bang.url, expected);
    }
}

#[test]
fn a_yahoo_search_says_its_words_are_utf8() {
    let yahoo = engine_by_id(&built_in_engines(), "yahoo");
    let expected = format!("https://search.yahoo.com/search?p={SENT}&ei=UTF-8");
    assert_eq!(return_in_the_command_bar(&yahoo), expected);
    let japan = Bangs::bundled()
        .find(&format!("{TYPED} !yj"))
        .expect("the Yahoo Japan bang");
    assert_eq!(
        japan.url,
        format!("https://search.yahoo.co.jp/search?p={SENT}&ei=UTF-8")
    );
}

#[test]
fn a_google_provider_row_says_its_words_are_utf8() {
    let rows = parse_provider_reply(
        &serde_json::json!(["NLP", [TYPED]]),
        Some("https://www.google.com/search?q={query}"),
    );
    let urls: Vec<&str> = rows.iter().map(|row| row.url.as_str()).collect();
    assert_eq!(
        urls,
        [format!("https://www.google.com/search?q={SENT}&ie=UTF-8")]
    );
}

#[test]
fn a_google_provider_template_ending_in_space_keeps_its_rows() {
    let template = Some("https://www.google.com/search?q={query} \n");
    let expected = format!("https://www.google.com/search?q={SENT}&ie=UTF-8");
    let typed = provider_scope_rows(TYPED, "own", "Own", template, &[], 8);
    let urls: Vec<Option<&str>> = typed.iter().map(Suggestion::url).collect();
    assert_eq!(urls, [Some(expected.as_str())]);
    let replied = parse_provider_reply(&serde_json::json!(["NLP", [TYPED]]), template);
    let urls: Vec<&str> = replied.iter().map(|row| row.url.as_str()).collect();
    assert_eq!(urls, [expected.as_str()]);
}

#[test]
fn every_built_in_google_search_says_its_words_are_utf8() {
    let silent: Vec<String> = built_in_engines()
        .into_iter()
        .map(|engine| engine.search_url(TYPED))
        .filter(|url| on_google_web_search(url) && !says_utf8(url))
        .collect();
    assert!(silent.is_empty(), "add ie=UTF-8 to {silent:?}");
}

#[test]
fn a_search_that_names_its_encoding_or_needs_none_stays_as_written() {
    for template in [
        "https://www.google.com/search?ie=UTF-8&q=%s",
        "https://www.google.com/search?q=%s&IE=utf-8",
        "https://search.yahoo.com/search?ei=UTF-8&p=%s",
        "https://images.search.yahoo.com/search/images?p=%s",
        "https://notsearch.yahoo.com/search?p=%s",
        "https://www.google.com/maps/search/%s",
        "https://www.bing.com/search?q=%s",
        "https://google.example.com/search?q=%s",
        "https://search.example/?from=google.com/search?q=%s",
    ] {
        let added = [added_by_hand("own", template)];
        let engine = engine_by_id(&all_engines(&added, &[], ""), "own");
        assert_eq!(engine.search_url(TYPED), template.replace("%s", SENT));
    }
}

#[test]
fn every_google_bang_says_its_words_are_utf8() {
    let list: serde_json::Value =
        serde_json::from_str(include_str!("../../../spec/data/bangList.json")).expect("bang list");
    let mut checked = 0;
    let mut silent = Vec::new();
    for table in ["ascii", "unicode"] {
        for line in list[table].as_str().expect("table").lines() {
            let trigger = line.split([' ', '\t']).next().expect("trigger");
            let found = Bangs::bundled()
                .find(&format!("{TYPED} !{trigger}"))
                .expect("a listed bang");
            if !on_google_web_search(&found.url) {
                continue;
            }
            checked += 1;
            if !says_utf8(&found.url) {
                silent.push(format!("!{trigger} {}", found.url));
            }
        }
    }
    assert!(checked > 100, "only {checked} Google bangs");
    assert!(
        silent.is_empty(),
        "{} of {checked} Google bangs don't say ie=UTF-8: {:?}",
        silent.len(),
        silent.first()
    );
}
