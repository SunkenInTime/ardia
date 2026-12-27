use ardia_state::actions::Action;
use ardia_state::omnibox::{SuggestOptions, SuggestionResult, build_suggestions};
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::WindowKind;
use ardia_state::{TabId, WindowId};
use ardia_ui::{HostCommand, UiHost};

use crate::common::Harness;

const GMAIL: &str = "https://gmail.com/";
const INBOX: &str = "https://mail.google.com/mail/u/0/";

impl Harness {
    fn tab(&self) -> TabId {
        self.active(&self.window())
    }

    fn typed(&self, window: &WindowId, tab: &TabId, url: &str) {
        self.app.note_typed_navigation(tab, url);
        self.app.send(HostCommand::Navigate(
            window.clone(),
            tab.clone(),
            url.to_owned(),
        ));
        self.pump();
    }

    fn type_into_bar(&self, url: &str) {
        let window = self.window();
        let tab = self.tab();
        self.typed(&window, &tab, url);
    }

    fn visit(&self, url: &str) {
        self.app.send(HostCommand::Navigate(
            self.window(),
            self.tab(),
            url.to_owned(),
        ));
        self.pump();
    }

    fn recorded(&self) -> Vec<(String, String)> {
        let state = self.app.store().snapshot();
        state
            .typed_redirects
            .profiles()
            .flat_map(|(_, rows)| rows.iter())
            .map(|row| (row.url.clone(), row.target_url.clone()))
            .collect()
    }

    fn suggest(&self, text: &str) -> SuggestionResult {
        let state = self.app.store().snapshot();
        let index = state.suggestion_index(&self.profile());
        let engine = state.default_search_engine(&self.profile());
        build_suggestions(
            text,
            &index,
            &[],
            &SuggestOptions::new(&engine, 1_795_000_100_000),
        )
    }
}

#[test]
fn typing_gma_after_a_typed_gmail_redirect_suggests_and_completes_gmail() {
    let h = Harness::new("redirects");
    h.engine.redirect(GMAIL, INBOX);
    h.type_into_bar(GMAIL);
    let state = h.app.store().snapshot();
    assert_eq!(
        state
            .active_tab(h.window().as_str())
            .map(|t| t.url.as_str()),
        Some(INBOX)
    );
    assert_eq!(h.recorded(), vec![(GMAIL.to_owned(), INBOX.to_owned())]);
    let result = h.suggest("gma");
    assert_eq!(result.completion, "il.com");
    assert_eq!(result.items.first().and_then(|s| s.url()), Some(GMAIL));
    let full = h.suggest("gmail.com");
    assert_eq!(full.items.first().and_then(|s| s.url()), Some(GMAIL));
}

#[test]
fn a_typed_redirect_takes_the_landing_pages_title() {
    let h = Harness::new("redirects");
    h.engine.redirect(GMAIL, INBOX);
    h.type_into_bar(GMAIL);
    let state = h.app.store().snapshot();
    let row = state
        .typed_redirects
        .profiles()
        .flat_map(|(_, rows)| rows.iter())
        .next()
        .cloned()
        .expect("a typed redirect");
    assert_eq!(row.title, "mail.google.com");
    assert_eq!(row.visits, 1);
}

#[test]
fn incognito_records_no_typed_redirect() {
    let h = Harness::new("redirects");
    h.engine.redirect(GMAIL, INBOX);
    h.act(Action::OpenWindow {
        kind: WindowKind::Incognito,
        profile: None,
        url: None,
        frame: None,
    });
    let private = h.window_of(WindowKind::Incognito);
    let tab = h.active(&private);
    h.typed(&private, &tab, GMAIL);
    assert!(h.recorded().is_empty());
}

#[test]
fn command_bar_history_off_records_and_shows_no_typed_redirect() {
    let h = Harness::new("redirects");
    h.engine.redirect(GMAIL, INBOX);
    h.type_into_bar(GMAIL);
    h.act(Action::UpdateSettings {
        patch: SettingsPatch::new().set("commandBarHistory", false),
        from_sync: false,
    });
    assert!(
        h.suggest("gma")
            .items
            .iter()
            .all(|s| s.url() != Some(GMAIL))
    );
    h.engine
        .redirect("https://fb.com/", "https://www.facebook.com/");
    h.type_into_bar("https://fb.com/");
    assert_eq!(h.recorded(), vec![(GMAIL.to_owned(), INBOX.to_owned())]);
}

#[test]
fn clearing_history_removes_typed_redirects() {
    let h = Harness::new("redirects");
    h.engine.redirect(GMAIL, INBOX);
    h.type_into_bar(GMAIL);
    assert_eq!(h.recorded().len(), 1);
    h.act(Action::ClearHistory {
        profile: h.profile(),
        since: None,
        until: i64::MAX,
    });
    assert!(h.recorded().is_empty());
    assert!(
        h.suggest("gma")
            .items
            .iter()
            .all(|s| s.url() != Some(GMAIL))
    );
}

#[test]
fn removing_the_suggestion_or_its_landing_page_removes_the_typed_redirect() {
    let h = Harness::new("redirects");
    h.engine.redirect(GMAIL, INBOX);
    h.engine
        .redirect("https://docs.new/", "https://docs.google.com/document/d/1");
    h.type_into_bar(GMAIL);
    h.type_into_bar("https://docs.new/");
    assert_eq!(h.recorded().len(), 2);
    h.act(Action::RemoveHistory {
        profile: h.profile(),
        url: GMAIL.to_owned(),
    });
    assert_eq!(
        h.recorded(),
        vec![(
            "https://docs.new/".to_owned(),
            "https://docs.google.com/document/d/1".to_owned()
        )]
    );
    h.act(Action::RemoveHistoryPages {
        profile: h.profile(),
        urls: vec!["https://docs.google.com/document/d/1".to_owned()],
    });
    assert!(h.recorded().is_empty());
}

#[test]
fn a_same_site_www_redirect_is_not_recorded() {
    let h = Harness::new("redirects");
    h.engine
        .redirect("https://example.com/", "https://www.example.com/home");
    h.type_into_bar("https://example.com/");
    assert!(h.recorded().is_empty());
}

#[test]
fn typing_from_a_page_on_another_site_records_nothing() {
    let h = Harness::new("redirects");
    h.visit("https://news.ycombinator.com/");
    h.type_into_bar("https://example.com/");
    assert!(h.recorded().is_empty());
}

#[test]
fn a_search_then_a_result_click_records_nothing() {
    let h = Harness::new("redirects");
    h.type_into_bar("https://www.google.com/search?q=private+words");
    h.visit("https://en.wikipedia.org/wiki/Words");
    assert!(h.recorded().is_empty());
}

#[test]
fn a_search_engine_that_redirects_to_another_site_records_no_search_terms() {
    let h = Harness::new("redirects");
    h.act(Action::UpdateSettings {
        patch: SettingsPatch::new().set(
            "customSearchEngines",
            serde_json::json!([{
                "id": "find",
                "name": "Find",
                "keyword": "find",
                "url": "https://search.example/find/%s"
            }]),
        ),
        from_sync: false,
    });
    let search = "https://search.example/find/private%20words";
    h.engine
        .redirect(search, "https://results.example/answer/private%20words");
    h.type_into_bar(search);
    let bang = "https://duckduckgo.com/?q=!w+private+words";
    h.engine
        .redirect(bang, "https://en.wikipedia.org/wiki/Private_words");
    h.type_into_bar(bang);
    assert!(h.recorded().is_empty(), "{:?}", h.recorded());
    h.engine.redirect(GMAIL, INBOX);
    h.type_into_bar(GMAIL);
    assert_eq!(h.recorded(), vec![(GMAIL.to_owned(), INBOX.to_owned())]);
}

#[test]
fn a_plain_navigation_that_redirects_records_nothing() {
    let h = Harness::new("redirects");
    h.engine.redirect(GMAIL, INBOX);
    h.visit(GMAIL);
    assert!(h.recorded().is_empty());
}

#[test]
fn deleting_the_profile_forgets_its_typed_redirects() {
    let h = Harness::new("redirects");
    h.act(Action::CreateProfile {
        name: "Work".into(),
        color: None,
        icon: None,
    });
    let state = h.app.store().snapshot();
    let work = state
        .profile_order
        .iter()
        .find(|p| state.profiles.get(*p).is_some_and(|p| p.name == "Work"))
        .cloned()
        .expect("the new profile");
    let engine = state.engine_profile(&work);
    drop(state);
    h.engine.redirect(GMAIL, INBOX);
    h.act(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(work.clone()),
        url: None,
        frame: None,
    });
    let window = {
        let state = h.app.store().snapshot();
        state
            .window_order
            .iter()
            .find(|id| {
                state
                    .window(id.as_str())
                    .is_some_and(|w| w.profile_id == work)
            })
            .cloned()
            .expect("a work window")
    };
    let tab = h.active(&window);
    h.typed(&window, &tab, GMAIL);
    assert_eq!(
        h.app.store().snapshot().typed_redirects.of(&engine).len(),
        1
    );
    h.act(Action::DeleteProfile { profile: work });
    assert!(
        h.app
            .store()
            .snapshot()
            .typed_redirects
            .of(&engine)
            .is_empty()
    );
}
