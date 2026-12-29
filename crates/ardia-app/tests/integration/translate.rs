use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ardia_app::translate::native::{Answer, Answered, LanguageStatus, Problem, Translator};
use ardia_app::translate::page::{OTHER_FRAME, PageOp, args_of, op_of};
use ardia_app::translate::{LANGUAGE_CHECK_GAP, LANGUAGE_WAIT};
use ardia_app::{AppCoordinator, CoordinatorConfig};
use ardia_engine::mock::MockCall;
use ardia_engine::{BrowserEngine, ContextMenuTarget, EngineEvent, MockBrowserEngine};
use ardia_state::actions::{Action, NewTab};
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::WindowKind;
use ardia_state::{Interest, ProfileId, TabId, Topics};
use ardia_ui::site::SiteAnswer;
use ardia_ui::{HostCommand, UiHost};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::common::fresh_store;

#[path = "translate_waits.rs"]
mod waits;

#[derive(Default)]
struct Model {
    opened: Mutex<Vec<String>>,
    cancelled: Mutex<Vec<String>>,
    broken: bool,
    slow: bool,
    downloading: AtomicBool,
    prepared: AtomicU64,
    problem: Mutex<Option<Problem>>,
    asking: Mutex<Option<futures::channel::oneshot::Receiver<()>>>,
    holds_answers: AtomicBool,
    held: Mutex<Vec<waits::Held>>,
}

struct FakeTranslator(Arc<Model>);

impl Translator for FakeTranslator {
    fn available(&self) -> bool {
        true
    }

    fn user_languages(&self) -> Vec<String> {
        vec!["en-US".to_owned()]
    }

    fn language_name(&self, language: &str) -> String {
        match language {
            "fr" => "French",
            "en" => "English",
            "de" => "German",
            other => other,
        }
        .to_owned()
    }

    fn detect(&self, text: &str) -> Option<String> {
        if text.contains("Bonjour") {
            Some("fr".to_owned())
        } else {
            text.contains("Hello").then(|| "en".to_owned())
        }
    }

    fn status(&self, _source: &str, _target: &str) -> Answer<LanguageStatus> {
        let model = Arc::clone(&self.0);
        Box::pin(async move {
            Ok(if model.downloading.load(Ordering::SeqCst) {
                LanguageStatus::Supported
            } else {
                LanguageStatus::Installed
            })
        })
    }

    fn supported_languages(&self) -> Answer<Vec<String>> {
        Box::pin(async { Ok(vec!["fr".to_owned(), "de".to_owned(), "en".to_owned()]) })
    }

    fn prepare(&self, _source: &str, _target: &str) -> Answer<()> {
        self.0.prepared.fetch_add(1, Ordering::SeqCst);
        let asking = self.0.asking.lock().take();
        Box::pin(async move {
            if let Some(asking) = asking {
                let _ = asking.await;
            }
            Ok(())
        })
    }

    fn ready(&self, _source: &str, target: &str) -> Answer<bool> {
        let model = Arc::clone(&self.0);
        let released = waits::held_if_asked(&model, Some(target));
        Box::pin(async move {
            if let Some(released) = released {
                let _ = released.await;
            }
            Ok(!model.downloading.load(Ordering::SeqCst))
        })
    }

    fn translate_blocks(
        &self,
        _source: &str,
        target: &str,
        blocks: Vec<Vec<String>>,
        _owner: &str,
    ) -> Answer<Answered> {
        let problem = self.0.problem.lock().clone();
        let broken = self.0.broken;
        let slow = self.0.slow;
        let target = target.to_owned();
        Box::pin(async move {
            if slow {
                std::thread::sleep(std::time::Duration::from_millis(
                    ardia_app::translate::PROGRESS_AFTER_MS + 100,
                ));
            }
            if broken {
                return Err("model down".to_owned());
            }
            if problem.is_some() {
                return Ok(Answered {
                    blocks: vec![None; blocks.len()],
                    problem,
                });
            }
            let blocks = blocks
                .into_iter()
                .map(|pieces| {
                    Some(
                        pieces
                            .into_iter()
                            .map(|piece| format!("[{target}]{piece}"))
                            .collect(),
                    )
                })
                .collect();
            Ok(Answered {
                blocks,
                problem: None,
            })
        })
    }

    fn open(&self, owner: &str) -> Answer<()> {
        self.0.opened.lock().push(owner.to_owned());
        let released = waits::held_if_asked(&self.0, None);
        Box::pin(async move {
            if let Some(released) = released {
                let _ = released.await;
            }
            Ok(())
        })
    }

    fn cancel(&self, owner: &str) {
        self.0.cancelled.lock().push(owner.to_owned());
    }
}

const ENGLISH: &str = "Hello everyone, here is a page that was translated into English.";
const FRENCH: &str = "Bonjour tout le monde, voici une page en français.";

#[derive(Default)]
struct Page {
    lang: &'static str,
    parts: Vec<String>,
    born: Option<f64>,
    strays: usize,
    active: bool,
    next_fails: bool,
    served: bool,
    applied: Vec<(i64, Option<String>)>,
    reverted: usize,
    asked: Vec<Vec<Value>>,
}

fn excludes(app: &AppCoordinator, tab: &TabId, excluded: bool) {
    let state = app.store().snapshot();
    excludes_in(app, &state.tab(tab.as_str()).unwrap().profile_id, excluded);
}

fn excludes_in(app: &AppCoordinator, profile: &ProfileId, excluded: bool) {
    let hosts: &[&str] = if excluded { &["lemonde.fr"] } else { &[] };
    let sites = json!({ profile.as_str(): hosts });
    app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("neverTranslateSites", sites),
        from_sync: false,
    })
    .unwrap();
}

struct Harness {
    engine: Arc<MockBrowserEngine>,
    app: Arc<AppCoordinator>,
    model: Arc<Model>,
    page: Arc<Mutex<Page>>,
}

impl Harness {
    fn new(broken: bool) -> Self {
        Self::with(broken, false)
    }

    fn with(broken: bool, slow: bool) -> Self {
        let store = Arc::new(fresh_store("translate"));
        let engine = Arc::new(MockBrowserEngine::started());
        let shared: Arc<dyn BrowserEngine> = engine.clone();
        let app = AppCoordinator::new(store, shared, CoordinatorConfig::default());
        app.set_waker(|| {});
        engine.set_policy(Arc::new(ardia_app::policy::AppPolicy::new(
            app.weak(),
            Vec::new(),
        )));
        app.start();
        let model = Arc::new(Model {
            broken,
            slow,
            ..Model::default()
        });
        app.set_translator(Arc::new(FakeTranslator(Arc::clone(&model))));
        let page = Arc::new(Mutex::new(Page {
            lang: "fr",
            parts: vec![FRENCH.repeat(30)],
            ..Page::default()
        }));
        let fake = Arc::clone(&page);
        engine.set_evaluator(move |_, expression| {
            let Some(op) = op_of(expression) else {
                return Ok(None);
            };
            let args = args_of(expression);
            let mut page = fake.lock();
            if page.strays > 0 {
                page.strays -= 1;
                return Ok(Some(json!(OTHER_FRAME)));
            }
            let answer = match op {
                PageOp::Sample => json!({
                    "lang": page.lang,
                    "parts": if page.active {
                        vec![ENGLISH.to_owned()]
                    } else {
                        page.parts.clone()
                    },
                    "active": page.active,
                    "born": page.born
                }),
                PageOp::Holds => json!(page.active),
                PageOp::Start => {
                    page.active = true;
                    json!(true)
                }
                PageOp::Next if page.next_fails => return Err(ardia_engine::EngineError::Cancelled),
                PageOp::Next => {
                    page.asked.push(args);
                    let first = !page.served;
                    page.served = true;
                    json!({
                        "passages": if first { json!([[1, [[2, "Bonjour"], [3, " le monde"]], 0]]) } else { json!([]) },
                        "more": false, "gone": !page.active, "done": 1, "total": 1
                    })
                }
                PageOp::Apply => {
                    if let Some(Value::Array(results)) = args.get(1) {
                        for result in results {
                            page.applied.push((
                                result[0].as_i64().unwrap_or_default(),
                                result[1].as_str().map(str::to_owned),
                            ));
                        }
                    }
                    json!(true)
                }
                PageOp::Revert => {
                    page.active = false;
                    page.reverted += 1;
                    json!(true)
                }
            };
            Ok(Some(Value::String(answer.to_string())))
        });
        let harness = Harness {
            engine,
            app,
            model,
            page,
        };
        harness.pump();
        harness
    }

    fn pump(&self) {
        for _ in 0..40 {
            self.app.poll_parked();
            if self.app.pump().rounds == 0 && self.app.poll_parked() == 0 {
                break;
            }
        }
    }

    fn open(&self, url: &str) -> TabId {
        let state = self.app.store().snapshot();
        let window = state
            .window_order
            .iter()
            .find(|id| {
                state
                    .window(id.as_str())
                    .is_some_and(|w| w.kind == WindowKind::Main)
            })
            .cloned()
            .expect("a window");
        let tab = self
            .app
            .dispatch_action(Action::NewTab {
                window,
                tab: NewTab {
                    url: Some(url.into()),
                    ..NewTab::default()
                },
            })
            .unwrap()
            .tab
            .unwrap();
        self.pump();
        tab
    }

    fn loading(&self, tab: &TabId, loading: bool) {
        let tab = self.app.engine_tab(tab).expect("an engine tab");
        self.engine
            .emit(EngineEvent::LoadingChanged { tab, loading });
        self.pump();
    }

    fn loaded(&self, tab: &TabId) {
        self.loading(tab, false);
    }

    fn moved_to(&self, tab: &TabId, url: &str) {
        let tab = self.app.engine_tab(tab).expect("an engine tab");
        let url = url.to_owned();
        self.engine.emit(EngineEvent::UrlChanged { tab, url });
        self.pump();
    }

    fn starts_reloading(&self, tab: &TabId) {
        {
            let mut page = self.page.lock();
            page.lang = "";
            page.parts.clear();
        }
        self.loading(tab, true);
    }

    fn settings_file_excludes(&self, tab: &TabId, excluded: bool) {
        excludes(&self.app, tab, excluded);
    }

    fn shows(&self, lang: &'static str, parts: &[&str]) {
        let mut page = self.page.lock();
        page.lang = lang;
        let times = 30 / parts.len().max(1);
        page.parts = parts.iter().map(|part| part.repeat(times)).collect();
    }

    fn hold_clock(&self) -> impl Fn(u64) + '_ {
        let start = Instant::now();
        let passed = Arc::new(AtomicU64::new(0));
        let pass = move |ms| {
            passed.fetch_add(ms, Ordering::SeqCst);
            let reading = passed.clone();
            self.app
                .set_clock(move || start + Duration::from_millis(reading.load(Ordering::SeqCst)));
            self.pump();
        };
        pass(0);
        pass
    }

    fn samples(&self) -> usize {
        let sampled = |call: &MockCall| matches!(call, MockCall::DevTools(_, method, Some(args)) if method == "Runtime.evaluate" && args["expression"].as_str().and_then(op_of) == Some(PageOp::Sample));
        self.engine
            .calls()
            .iter()
            .filter(|call| sampled(call))
            .count()
    }

    fn offer(&self, tab: &TabId) -> Option<String> {
        let source = self.app.translate_view(tab).source;
        let page = ContextMenuTarget::Page("https://lemonde.fr/".into());
        let tab = self.app.engine_tab(tab).expect("an engine tab");
        let menu = self.engine.simulate_context_menu(tab, page);
        let listed = menu.iter().any(|item| item.id == "translatePage");
        assert_eq!(listed, source.is_some(), "both menus agree");
        source
    }

    fn toasts(&self) -> Vec<String> {
        let state = self.app.store().snapshot();
        state
            .window_order
            .iter()
            .filter_map(|id| state.window(id.as_str()))
            .flat_map(|w| w.chrome.toasts.iter().map(|t| t.message.clone()))
            .collect()
    }
}

#[test]
fn a_foreign_page_is_detected_translated_and_reverted() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    let view = h.app.translate_view(&tab);
    assert!(view.available);
    assert_eq!(view.source.as_deref(), Some("fr"));
    assert_eq!(view.target_name, "English");
    assert!(!view.translated);

    h.app
        .send(HostCommand::SiteAnswer(tab.clone(), SiteAnswer::Translate));
    h.pump();
    let view = h.app.translate_view(&tab);
    assert!(view.translated);
    assert_eq!(view.source_name, "French");
    assert_eq!(h.model.opened.lock().len(), 1);
    {
        let page = h.page.lock();
        assert!(page.applied.contains(&(2, Some("[en]Bonjour".to_owned()))));
        assert!(
            page.applied
                .contains(&(3, Some("[en] le monde".to_owned())))
        );
    }
    assert!(h.toasts().iter().any(|t| t == "Translated to English"));

    h.app.send(HostCommand::SiteAnswer(
        tab.clone(),
        SiteAnswer::ShowOriginal,
    ));
    h.pump();
    assert!(!h.app.translate_view(&tab).translated);
    assert_eq!(h.page.lock().reverted, 2);
    let token = h.model.opened.lock()[0].clone();
    assert!(!token.is_empty());
    let mut reverts = Vec::new();
    for call in h.engine.calls() {
        if let MockCall::DevTools(_, _, Some(params)) = call
            && let Some(expression) = params["expression"].as_str()
            && op_of(expression) == Some(PageOp::Revert)
        {
            reverts.push(args_of(expression));
        }
    }
    assert_eq!(reverts, [vec![Value::Null], vec![json!(token)]]);
    assert_eq!(h.model.cancelled.lock().len(), 1);
    assert!(h.toasts().iter().any(|t| t == "Translated back to French"));
}

#[test]
fn the_first_pass_asks_the_page_only_for_what_is_on_screen() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    h.app
        .send(HostCommand::SiteAnswer(tab.clone(), SiteAnswer::Translate));
    h.pump();
    assert!(h.app.translate_view(&tab).translated);
    let asked = h.page.lock().asked.clone();
    assert!(!asked.is_empty());
    assert!(
        asked.iter().all(|args| args.get(3) == Some(&json!(true))),
        "the first pass finishes with the screen, and the follow pass translates the rest of the page: {asked:?}"
    );
}

#[test]
fn a_finished_translation_takes_its_progress_toast_away() {
    let h = Harness::with(false, true);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    let shown = Arc::new(Mutex::new(false));
    let seen = Arc::clone(&shown);
    h.app.store().on_commit(move |state| {
        let progress = state.window_order.iter().any(|id| {
            state.window(id.as_str()).is_some_and(|w| {
                w.chrome
                    .toasts
                    .iter()
                    .any(|t| t.id == ardia_app::translate::PROGRESS_TOAST_ID)
            })
        });
        if progress {
            *seen.lock() = true;
        }
    });
    h.app
        .send(HostCommand::SiteAnswer(tab.clone(), SiteAnswer::Translate));
    h.pump();
    assert!(h.app.translate_view(&tab).translated);
    assert!(*shown.lock(), "a slow model shows the progress toast");
    assert_eq!(h.toasts(), vec!["Translated to English".to_owned()]);
}

#[test]
fn a_first_pass_that_loses_the_page_reverts_it_and_can_translate_again() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    h.page.lock().next_fails = true;
    h.app
        .send(HostCommand::SiteAnswer(tab.clone(), SiteAnswer::Translate));
    h.pump();
    assert!(!h.app.translate_view(&tab).translated);
    assert!(!h.page.lock().active);
    assert_eq!(h.page.lock().reverted, 2);
    let token = h.model.opened.lock()[0].clone();
    assert!(h.model.cancelled.lock().contains(&token));
    assert!(
        !h.toasts()
            .iter()
            .any(|t| t.starts_with("Translation error"))
    );

    h.page.lock().next_fails = false;
    h.app
        .send(HostCommand::SiteAnswer(tab.clone(), SiteAnswer::Translate));
    h.pump();
    assert!(h.app.translate_view(&tab).translated);
}

#[test]
fn a_dead_model_reverts_and_says_why() {
    let h = Harness::new(true);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    h.app
        .send(HostCommand::SiteAnswer(tab.clone(), SiteAnswer::Translate));
    h.pump();
    assert!(!h.app.translate_view(&tab).translated);
    assert!(
        h.toasts()
            .iter()
            .any(|t| t == "Translation error (model down)")
    );
}

const STARTS_LATER: &str = "Translating to English…\nStarts once the languages have downloaded";

struct Waiting<'a> {
    h: &'a Harness,
    tab: TabId,
}

impl Waiting<'_> {
    fn ask(&self) {
        let answer = HostCommand::SiteAnswer(self.tab.clone(), SiteAnswer::Translate);
        self.h.app.send(answer);
        self.h.pump();
    }

    fn untouched(&self, why: &str) {
        assert!(!self.h.app.translate_view(&self.tab).translated, "{why}");
        assert!(self.h.page.lock().applied.is_empty(), "{why}");
        assert!(self.h.model.opened.lock().is_empty(), "{why}");
    }
}

fn waiting_for_languages(h: &Harness) -> Waiting<'_> {
    h.model.downloading.store(true, Ordering::SeqCst);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    let waiting = Waiting { h, tab };
    waiting.ask();
    assert_eq!(h.toasts(), vec![STARTS_LATER.to_owned()]);
    waiting.untouched("nothing starts before the languages are there");
    waiting
}

const GAP: u64 = LANGUAGE_CHECK_GAP.as_millis() as u64;
const CHECKS: u64 = LANGUAGE_WAIT.as_millis() as u64 / GAP;

#[test]
fn a_page_translates_by_itself_once_its_languages_have_downloaded() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    for _ in 2..CHECKS {
        pass(GAP);
    }
    waiting.untouched("still downloading");
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    assert!(h.app.translate_view(&waiting.tab).translated);
    assert_eq!(h.toasts().last().unwrap(), "Translated to English");
    assert_eq!(
        h.page.lock().applied[0],
        (2, Some("[en]Bonjour".to_owned()))
    );
    assert_eq!(h.model.prepared.load(Ordering::SeqCst), 1);
}

#[test]
fn a_reload_keeps_the_wait_because_it_is_still_the_page_that_was_asked_for() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    h.loading(&waiting.tab, true);
    h.moved_to(&waiting.tab, "https://lemonde.fr/");
    h.loaded(&waiting.tab);
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    assert!(h.app.translate_view(&waiting.tab).translated);
}

#[test]
fn a_site_that_is_never_translated_still_waits_when_asked_and_a_switch_back_revives_nothing() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    let never = |on| {
        let answer = SiteAnswer::NeverTranslate(on);
        h.app
            .send(HostCommand::SiteAnswer(waiting.tab.clone(), answer));
        h.pump();
    };
    never(true);
    never(false);
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    waiting.untouched("the switch ended the wait");
    never(true);
    h.model.downloading.store(true, Ordering::SeqCst);
    waiting.ask();
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    assert!(
        h.app.translate_view(&waiting.tab).translated,
        "asked for on purpose"
    );
}

#[test]
fn a_reload_without_text_yet_translates_from_the_language_that_was_waited_for() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    h.starts_reloading(&waiting.tab);
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    assert!(h.app.translate_view(&waiting.tab).translated);
    assert_eq!(h.toasts().last().unwrap(), "Translated to English");
}

#[test]
fn a_site_excluded_in_the_settings_file_ends_the_wait_even_if_it_is_allowed_again() {
    for allowed_again in [false, true] {
        let h = Harness::new(false);
        let pass = h.hold_clock();
        let waiting = waiting_for_languages(&h);
        h.settings_file_excludes(&waiting.tab, true);
        if allowed_again {
            h.settings_file_excludes(&waiting.tab, false);
        }
        h.model.downloading.store(false, Ordering::SeqCst);
        pass(GAP);
        waiting.untouched("the exclusion ended the wait");
    }
}

fn before_settings_changes_arrive(
    h: &Harness,
    act: impl FnOnce(&Arc<AppCoordinator>) + Send + 'static,
) {
    let (app, act) = (Arc::clone(&h.app), Mutex::new(Some(act)));
    let _listening = h
        .app
        .store()
        .subscribe(Interest::Topics(Topics::SETTINGS), move |_| {
            let act = act.lock().take();
            if let Some(act) = act {
                act(&app);
            }
        });
    h.app
        .dispatch_action(Action::UpdateSettings {
            patch: SettingsPatch::new().set("hideToolbarWhileScrolling", true),
            from_sync: false,
        })
        .unwrap();
}

fn the_languages_arrive(app: &Arc<AppCoordinator>, model: &Model) {
    model.downloading.store(false, Ordering::SeqCst);
    let later = Instant::now() + LANGUAGE_CHECK_GAP * 2;
    app.set_clock(move || later);
    app.poll_parked();
}

#[test]
fn an_exclusion_that_has_not_arrived_yet_already_stops_the_wait() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    let (tab, model) = (waiting.tab.clone(), Arc::clone(&h.model));
    before_settings_changes_arrive(&h, move |app| {
        excludes(app, &tab, true);
        the_languages_arrive(app, &model);
    });
    h.pump();
    pass(2 * GAP);
    pass(GAP);
    waiting.untouched("the site was excluded before the languages were there");
}

#[test]
fn a_wait_that_resumes_is_still_the_request_from_before_the_exclusion() {
    let h = Harness::new(false);
    let _pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    let (tab, model) = (waiting.tab.clone(), Arc::clone(&h.model));
    let asking = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asking);
    before_settings_changes_arrive(&h, move |app| {
        excludes(app, &tab, true);
        excludes(app, &tab, false);
        model.holds_answers.store(true, Ordering::SeqCst);
        the_languages_arrive(app, &model);
        seen.lock().push(waits::release_all(&model));
        app.poll_parked();
        seen.lock().push(model.held.lock().len());
    });
    assert_eq!(
        *asking.lock(),
        [1, 1],
        "first the wait asks the Mac, then the translation"
    );
    h.pump();
    while waits::release_all(&h.model) > 0 {
        h.pump();
    }
    assert!(!h.app.translate_view(&waiting.tab).translated);
    assert!(h.page.lock().applied.is_empty());
}

#[test]
fn an_exclusion_that_arrives_late_never_ends_a_newer_request() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    let tab = waiting.tab.clone();
    before_settings_changes_arrive(&h, move |app| {
        excludes(app, &tab, true);
        excludes(app, &tab, false);
        app.send(HostCommand::SiteAnswer(tab, SiteAnswer::Translate));
    });
    h.pump();
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    assert!(h.app.translate_view(&waiting.tab).translated);
}

#[test]
fn a_tab_moved_to_a_profile_that_excludes_its_site_ends_the_wait() {
    for excluded in [true, false] {
        let h = Harness::new(false);
        let pass = h.hold_clock();
        let work = h
            .app
            .dispatch_action(Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .unwrap()
            .profile
            .unwrap();
        excludes_in(&h.app, &work, excluded);
        h.app
            .dispatch_action(Action::UpdateSettings {
                patch: SettingsPatch::new().set("warnBeforeMovingTabsToProfile", false),
                from_sync: false,
            })
            .unwrap();
        let waiting = waiting_for_languages(&h);
        h.app
            .dispatch_action(Action::MoveTabsToProfile {
                tabs: vec![waiting.tab.clone()],
                profile: work.clone(),
                before: None,
                background: false,
            })
            .unwrap();
        h.pump();
        let state = h.app.store().snapshot();
        let moved = state.tab(waiting.tab.as_str()).expect("the same tab");
        assert_eq!(moved.profile_id, work);
        h.model.downloading.store(false, Ordering::SeqCst);
        pass(GAP);
        assert_eq!(
            h.app.translate_view(&waiting.tab).translated,
            !excluded,
            "the exclusion decides, not the move"
        );
    }
}

#[test]
fn a_request_on_an_excluded_site_outlives_other_settings_changes() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    h.settings_file_excludes(&waiting.tab, true);
    h.pump();
    waiting.ask();
    h.app
        .dispatch_action(Action::UpdateSettings {
            patch: SettingsPatch::new().set("hideToolbarWhileScrolling", true),
            from_sync: false,
        })
        .unwrap();
    h.pump();
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    assert!(h.app.translate_view(&waiting.tab).translated);
}

#[test]
fn a_request_made_after_an_exclusion_came_and_went_is_kept() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    h.settings_file_excludes(&waiting.tab, true);
    h.settings_file_excludes(&waiting.tab, false);
    waiting.ask();
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    assert!(h.app.translate_view(&waiting.tab).translated);
}

#[test]
fn an_older_request_that_reads_the_page_late_never_replaces_the_newer_one() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    h.model.downloading.store(true, Ordering::SeqCst);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    let ask = |target: &str| {
        let answer = SiteAnswer::TranslateTo(target.to_owned());
        h.app.send(HostCommand::SiteAnswer(tab.clone(), answer));
        h.pump();
    };
    h.engine.gate().hold(|kind| {
        matches!(kind, ardia_engine::mock_gate::HeldKind::DevTools { method, .. }
            if method == "Runtime.evaluate")
    });
    ask("de");
    assert!(!h.engine.gate().held().is_empty());
    h.engine.gate().stop_holding();
    ask("es");
    while h.engine.gate().release_all() > 0 {
        h.pump();
    }
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    pass(GAP);
    assert_eq!(
        h.page.lock().applied[0],
        (2, Some("[es]Bonjour".to_owned()))
    );
}

#[test]
fn a_page_left_while_the_mac_asks_is_forgotten() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let (answer, asking) = futures::channel::oneshot::channel();
    *h.model.asking.lock() = Some(asking);
    h.model.downloading.store(true, Ordering::SeqCst);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    let waiting = Waiting { h: &h, tab };
    waiting.ask();
    h.moved_to(&waiting.tab, "https://lemonde.fr/autre");
    answer.send(()).unwrap();
    h.pump();
    assert_eq!(h.toasts(), Vec::<String>::new());
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP);
    waiting.untouched("the prompt was for another page");
}

#[test]
fn asking_again_during_the_wait_asks_the_mac_again_and_translates_once() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let waiting = waiting_for_languages(&h);
    pass(GAP / 2);
    waiting.ask();
    assert_eq!(
        h.model.prepared.load(Ordering::SeqCst),
        2,
        "nobody may have pressed Download the first time, so the Mac gets to ask"
    );
    h.model.downloading.store(false, Ordering::SeqCst);
    pass(GAP / 2);
    waiting.untouched("the first wait is over");
    pass(GAP);
    pass(GAP);
    assert_eq!(h.model.opened.lock().len(), 1);
    assert!(h.app.translate_view(&waiting.tab).translated);
}

#[test]
fn a_wait_for_languages_ends_with_its_page_its_tab_its_site_or_its_time() {
    for ending in [
        "another page",
        "there and back",
        "closed",
        "never translate",
        "too long",
    ] {
        let h = Harness::new(false);
        let pass = h.hold_clock();
        let waiting = waiting_for_languages(&h);
        let tab = &waiting.tab;
        match ending {
            "another page" => h.moved_to(tab, "https://lemonde.fr/autre"),
            "there and back" => {
                h.moved_to(tab, "https://lemonde.fr/autre");
                h.moved_to(tab, "https://lemonde.fr/");
            }
            "closed" => {
                h.app
                    .dispatch_action(Action::CloseTabs {
                        tabs: vec![tab.clone()],
                        last_closes_window: false,
                    })
                    .unwrap();
            }
            "never translate" => {
                let never = SiteAnswer::NeverTranslate(true);
                h.app.send(HostCommand::SiteAnswer(tab.clone(), never));
            }
            _ => (0..CHECKS).for_each(|_| pass(GAP)),
        }
        h.pump();
        h.model.downloading.store(false, Ordering::SeqCst);
        pass(GAP);
        pass(GAP);
        waiting.untouched(ending);
        assert!(
            !h.toasts().iter().any(|toast| toast.contains("error")),
            "{ending}"
        );
    }
}

#[test]
fn waiting_for_languages_never_keeps_the_app_alive() {
    let h = Harness::new(false);
    drop(h.hold_clock());
    waiting_for_languages(&h);
    lets_go_of_the_app(h);
}

#[test]
fn a_translation_the_mac_refuses_says_what_the_mac_said() {
    for (problem, said) in [
        (
            Problem::Other("Unable to Translate".to_owned()),
            "Unable to Translate",
        ),
        (Problem::NotInstalled, "the languages aren't downloaded yet"),
    ] {
        let h = Harness::new(false);
        *h.model.problem.lock() = Some(problem);
        let tab = h.open("https://lemonde.fr/");
        h.loaded(&tab);
        h.app
            .send(HostCommand::SiteAnswer(tab.clone(), SiteAnswer::Translate));
        h.pump();
        assert!(!h.app.translate_view(&tab).translated);
        assert_eq!(h.toasts(), vec![format!("Translation error ({said})")]);
    }
}

#[test]
fn never_translating_a_site_hides_the_offer_and_languages_list_loads() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    h.app.send(HostCommand::SiteAnswer(
        tab.clone(),
        SiteAnswer::NeverTranslate(true),
    ));
    h.pump();
    let view = h.app.translate_view(&tab);
    assert!(view.never);
    assert_eq!(view.source, None);
    let sites = h
        .app
        .store()
        .snapshot()
        .settings
        .never_translate_sites
        .clone();
    assert!(
        sites
            .values()
            .any(|list| list.contains(&"lemonde.fr".to_owned()))
    );
    assert!(h.app.translate_languages(&tab).is_empty());
    h.pump();
    let languages = h.app.translate_languages(&tab);
    assert_eq!(
        languages
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>(),
        vec!["English", "French", "German"]
    );
}

#[test]
fn the_page_menu_offers_translate_then_show_original() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    let engine_tab = h.app.engine_tab(&tab).expect("an engine tab");
    let titles = |engine_tab| {
        h.engine
            .simulate_context_menu(
                engine_tab,
                ContextMenuTarget::Page("https://lemonde.fr/".into()),
            )
            .into_iter()
            .map(|item| (item.id, item.title))
            .collect::<Vec<_>>()
    };
    let offer = vec![(
        "translatePage".to_owned(),
        "Translate to English".to_owned(),
    )];
    let pick = |item: &str| {
        h.engine.emit(EngineEvent::ContextMenuCommand {
            tab: engine_tab,
            item: item.into(),
            text: String::new(),
            modifiers: json!({}),
        });
        h.pump();
    };

    h.loaded(&tab);
    assert_eq!(titles(engine_tab), offer);

    pick("translatePage");
    assert!(h.app.translate_view(&tab).translated);
    assert_eq!(
        titles(engine_tab),
        vec![("showOriginal".to_owned(), "Show Original".to_owned())]
    );

    pick("showOriginal");
    assert!(!h.app.translate_view(&tab).translated);
    assert!(h.toasts().iter().any(|t| t == "Translated back to French"));
    assert_eq!(titles(engine_tab), offer);

    h.engine.emit(EngineEvent::LoadingChanged {
        tab: engine_tab,
        loading: true,
    });
    h.pump();
    assert!(
        titles(engine_tab).is_empty(),
        "a new document drops the last page's language"
    );
    h.loaded(&tab);
    assert_eq!(titles(engine_tab), offer);

    let other = h.open("https://lemonde.fr/monde/");
    h.loaded(&other);
    let other_engine = h.app.engine_tab(&other).expect("an engine tab");
    assert_eq!(titles(other_engine), offer);
    h.app.send(HostCommand::SiteAnswer(
        tab.clone(),
        SiteAnswer::NeverTranslate(true),
    ));
    h.pump();
    assert!(
        titles(other_engine).is_empty(),
        "never translating the site reaches its other tabs"
    );
    h.app.send(HostCommand::SiteAnswer(
        tab.clone(),
        SiteAnswer::NeverTranslate(false),
    ));
    h.pump();
    assert_eq!(
        titles(other_engine),
        offer,
        "translating the site again reaches its other tabs"
    );

    pick("translatePage");
    h.engine.emit(EngineEvent::LoadingChanged {
        tab: engine_tab,
        loading: true,
    });
    h.pump();
    pick("showOriginal");
    assert!(
        titles(engine_tab).is_empty(),
        "showing the original during navigation must not restore the previous document's language"
    );
    h.loaded(&tab);
    assert_eq!(titles(engine_tab), offer);
}

#[test]
fn never_translate_refresh_waits_for_navigation_to_finish() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    let other = h.open("https://lemonde.fr/monde/");
    h.loaded(&tab);
    h.loaded(&other);
    let engine_tab = h.app.engine_tab(&other).expect("an engine tab");
    let menu = || {
        h.engine.simulate_context_menu(
            engine_tab,
            ContextMenuTarget::Page("https://lemonde.fr/monde/".into()),
        )
    };
    h.app.send(HostCommand::SiteAnswer(
        tab.clone(),
        SiteAnswer::NeverTranslate(true),
    ));
    h.pump();
    h.engine.emit(EngineEvent::LoadingChanged {
        tab: engine_tab,
        loading: true,
    });
    h.pump();
    h.app.send(HostCommand::SiteAnswer(
        tab,
        SiteAnswer::NeverTranslate(false),
    ));
    h.pump();
    assert!(
        menu().is_empty(),
        "preference refresh must not detect the old document while another tab navigates"
    );
    h.loaded(&other);
    assert_eq!(menu()[0].id, "translatePage");
}

#[test]
fn show_original_drops_detection_of_the_translated_document() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    let engine_tab = h.app.engine_tab(&tab).expect("an engine tab");
    let pick = |item: &str| {
        h.engine.emit(EngineEvent::ContextMenuCommand {
            tab: engine_tab,
            item: item.into(),
            text: String::new(),
            modifiers: json!({}),
        });
        h.pump();
    };
    h.loaded(&tab);
    pick("translatePage");
    assert!(h.app.translate_view(&tab).translated);
    h.engine.gate().hold(move |kind| {
        matches!(kind, ardia_engine::mock_gate::HeldKind::DevTools { tab, method }
            if *tab == engine_tab && method == "Runtime.evaluate")
    });
    h.loaded(&tab);
    assert_eq!(h.engine.gate().held().len(), 1);
    h.engine.gate().stop_holding();
    pick("showOriginal");
    assert!(!h.app.translate_view(&tab).translated);
    assert_eq!(h.app.translate_view(&tab).source.as_deref(), Some("fr"));
    assert_eq!(h.engine.gate().release_all(), 1);
    h.pump();
    assert_eq!(
        h.app.translate_view(&tab).source.as_deref(),
        Some("fr"),
        "a late sample of translated text must not clear the restored document's language"
    );
    let menu = h.engine.simulate_context_menu(
        engine_tab,
        ContextMenuTarget::Page("https://lemonde.fr/".into()),
    );
    assert_eq!(menu[0].id, "translatePage");
}

#[test]
fn a_page_whose_text_comes_after_it_loaded_is_still_offered() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let tab = h.open("https://lemonde.fr/");
    h.shows("en", &[]);
    h.loaded(&tab);
    assert_eq!(h.offer(&tab), None);
    h.shows("en", &[FRENCH]);
    pass(999);
    assert_eq!(h.offer(&tab), None);
    pass(1);
    assert_eq!(h.offer(&tab).as_deref(), Some("fr"));
    let asked = h.samples();
    pass(60_000);
    assert_eq!(h.samples(), asked, "a page with enough text is left alone");
}

#[test]
fn a_web_app_that_moves_on_without_loading_is_asked_again() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let tab = h.open("https://lemonde.fr/");
    h.shows("en", &[ENGLISH]);
    h.loaded(&tab);
    assert_eq!(h.offer(&tab), None);
    let asked = h.samples();
    h.moved_to(&tab, "https://lemonde.fr/#top");
    pass(60_000);
    assert_eq!(h.samples(), asked, "a jump within the page asks nothing");
    h.moved_to(&tab, "https://lemonde.fr/monde/");
    h.shows("en", &[FRENCH]);
    pass(1000);
    assert_eq!(h.offer(&tab).as_deref(), Some("fr"));
    h.shows("en", &[ENGLISH]);
    pass(2000);
    assert_eq!(h.offer(&tab), None, "the page it settles on decides");
    pass(60_000);
    assert_eq!(h.samples(), asked + 2);
}

#[test]
fn a_page_that_never_finishes_loading_is_offered_once_it_is_the_new_page() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let tab = h.open("https://lemonde.fr/");
    h.loaded(&tab);
    assert_eq!(h.offer(&tab).as_deref(), Some("fr"));
    h.page.lock().born = Some(1.0);
    h.loading(&tab, true);
    pass(3000);
    assert_eq!(h.offer(&tab), None, "the page being left doesn't count");
    h.page.lock().born = Some(ardia_state::store::now_ms() as f64);
    pass(5000);
    assert_eq!(h.offer(&tab).as_deref(), Some("fr"));
}

#[test]
fn an_english_menu_above_a_french_page_doesnt_hide_the_offer() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    h.shows("fr", &[ENGLISH, FRENCH, FRENCH, FRENCH, FRENCH]);
    h.loaded(&tab);
    assert_eq!(h.offer(&tab).as_deref(), Some("fr"));
    h.shows("en", &[FRENCH, ENGLISH, ENGLISH, ENGLISH, FRENCH]);
    h.loading(&tab, true);
    h.loaded(&tab);
    assert_eq!(h.offer(&tab), None, "a mostly English page stays as it was");
}

#[test]
fn a_kept_world_that_now_belongs_to_another_frame_is_opened_again() {
    let h = Harness::new(false);
    let tab = h.open("https://lemonde.fr/");
    let opened = || {
        let world = |call: &MockCall| matches!(call, MockCall::DevTools(_, method, _) if method == "Page.createIsolatedWorld");
        h.engine.calls().iter().filter(|call| world(call)).count()
    };
    h.loaded(&tab);
    let before = opened();
    h.page.lock().strays = 1;
    h.loaded(&tab);
    assert_eq!(
        opened(),
        before + 2,
        "a load opens a new one, and so does a frame inside the page"
    );
    assert_eq!(h.offer(&tab).as_deref(), Some("fr"));
}

#[test]
fn waiting_to_ask_a_page_again_never_keeps_the_app_alive() {
    let h = Harness::new(false);
    drop(h.hold_clock());
    let tab = h.open("https://lemonde.fr/");
    h.shows("fr", &[]);
    h.loaded(&tab);
    lets_go_of_the_app(h);
}

fn lets_go_of_the_app(h: Harness) {
    let app = Arc::downgrade(&h.app);
    drop(h);
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.upgrade().is_some() {
        assert!(Instant::now() < deadline, "the wait still holds the app");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn keeping_a_page_translated_never_keeps_the_app_alive() {
    for reloading in [false, true] {
        let h = Harness::new(false);
        let tab = h.open("https://lemonde.fr/");
        h.loaded(&tab);
        h.app
            .send(HostCommand::SiteAnswer(tab.clone(), SiteAnswer::Translate));
        h.pump();
        assert!(h.app.translate_view(&tab).translated);
        if reloading {
            h.loading(&tab, true);
            assert!(h.app.translate_view(&tab).translated);
        }
        lets_go_of_the_app(h);
    }
}

#[test]
fn an_answer_from_before_a_web_app_moved_on_is_never_offered() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let tab = h.open("https://lemonde.fr/");
    h.shows("en", &[ENGLISH]);
    h.loaded(&tab);
    h.moved_to(&tab, "https://lemonde.fr/monde/");
    h.shows("fr", &[FRENCH]);
    h.engine.gate().hold(|kind| {
        matches!(kind, ardia_engine::mock_gate::HeldKind::DevTools { method, .. }
            if method == "Runtime.evaluate")
    });
    pass(1000);
    assert_eq!(h.engine.gate().held().len(), 1);
    h.engine.gate().stop_holding();
    h.moved_to(&tab, "https://lemonde.fr/en/");
    h.shows("en", &[ENGLISH]);
    assert_eq!(h.engine.gate().release_all(), 1);
    h.pump();
    assert_eq!(h.offer(&tab), None, "the French page is already gone");
    pass(60_000);
    assert_eq!(h.offer(&tab), None);
}

#[test]
fn an_outdated_check_never_hides_that_the_page_moved_on() {
    let h = Harness::new(false);
    let pass = h.hold_clock();
    let tab = h.open("https://lemonde.fr/");
    h.shows("en", &[ENGLISH]);
    h.loaded(&tab);
    h.moved_to(&tab, "https://lemonde.fr/one/");
    pass(1000);
    h.engine.gate().hold(|kind| {
        matches!(kind, ardia_engine::mock_gate::HeldKind::DevTools { method, .. }
            if method == "Runtime.evaluate")
    });
    pass(2000);
    let outdated = h.engine.gate().held()[0].id;
    h.loaded(&tab);
    let current = h.engine.gate().held()[1].id;
    h.moved_to(&tab, "https://lemonde.fr/monde/");
    h.shows("fr", &[FRENCH]);
    assert!(h.engine.gate().cancel(outdated));
    h.pump();
    let again = h.engine.gate().held()[1].id;
    assert!(
        h.engine.gate().cancel(again),
        "the outdated check tries twice"
    );
    h.pump();
    assert!(h.engine.gate().release(current));
    h.engine.gate().stop_holding();
    h.pump();
    pass(1000);
    assert_eq!(h.offer(&tab).as_deref(), Some("fr"));
}
