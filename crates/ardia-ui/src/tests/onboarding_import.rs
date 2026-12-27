use std::sync::Arc;

use ardia_state::model::TabLayout;
use gpui::accesskit::Role;
use gpui::{TestAppContext, WindowHandle};

use super::a11y_scenes_browser::press;
use super::a11y_scenes_onboarding::{onboarding_window, show_question};
use super::onboarding_keys::use_own_engine;
use super::support::OpenWindow as _;
use crate::UiHost as _;
use crate::host_data::{
    EngineChoice, EngineNotice, ImportBrowser, ImportBrowserProfile, ImportProgress, ImportStage,
    StageState,
};
use crate::i18n::{Locale, with_locale};
use crate::import::{CANCELLED, DONE_DELAY, ImportWindowView, Stage};
use crate::mock::{HostCall, MockUiHost};
use crate::onboarding::OnboardingWindowView;
use crate::onboarding::flow::{QuestionId, Source, patch};
use crate::onboarding::source::{imported, source_tiles_on};
use crate::platform_copy::{Platform, appearance_follows, auto_appearance};

type Welcome = WindowHandle<OnboardingWindowView>;

fn browser(id: &str, name: &str) -> ImportBrowser {
    ImportBrowser {
        id: id.into(),
        name: name.into(),
        profiles: vec![ImportBrowserProfile {
            id: "Default".into(),
            is_default: true,
            ..Default::default()
        }],
        kinds: vec!["bookmarks".into(), "history".into()],
        ..Default::default()
    }
}

fn welcome(cx: &mut TestAppContext) -> (Arc<MockUiHost>, Welcome) {
    let (host, handle) = onboarding_window(cx);
    host.set_import_progress(None);
    host.set_import_browsers(Some(vec![
        browser("chrome", "Google Chrome"),
        browser("firefox", "Firefox"),
        browser("opera", "Opera"),
    ]));
    cx.run_until_parked();
    show_question(cx, handle, QuestionId::Source);
    handle.with_view(cx, |view, _, _| {
        let found = ["chrome".to_owned(), "firefox".to_owned()];
        view.tiles = source_tiles_on(false, |_| false, &found);
    });
    (host, handle)
}

fn card(cx: &mut TestAppContext, handle: Welcome, source: Source) -> [String; 3] {
    handle.with_view(cx, |view, window, _| {
        view.flow.follow_tile(Some(source));
        window.refresh();
    });
    cx.run_until_parked();
    handle.read_view(cx, |view, _| view.source_motion.shown())
}

fn import_window(cx: &mut TestAppContext) -> Option<WindowHandle<ImportWindowView>> {
    cx.windows()
        .into_iter()
        .find_map(|window| window.downcast::<ImportWindowView>())
}

fn press_import(
    cx: &mut TestAppContext,
    host: &Arc<MockUiHost>,
    handle: Welcome,
    label: &str,
) -> WindowHandle<ImportWindowView> {
    assert!(
        press(cx, handle.into(), Role::Button, label),
        "{label} is offered"
    );
    cx.run_until_parked();
    if import_window(cx).is_none() {
        let host = host.clone();
        cx.update(|cx| crate::open_import_window(host, cx))
            .expect("import opens");
        cx.run_until_parked();
    }
    import_window(cx).expect("an import window")
}

fn send(cx: &mut TestAppContext, import: WindowHandle<ImportWindowView>, command: &str) {
    import.with_view(cx, |view, window, cx| {
        view.handle_command(command, window, cx);
    });
    cx.run_until_parked();
}

fn finish(cx: &mut TestAppContext, host: &MockUiHost, history: StageState) {
    let mut progress = host.import_progress().expect("a run");
    progress.stages[0].done = 8;
    progress.stages[0].state = StageState::Done;
    progress.stages[1].state = history;
    progress.finished = true;
    host.set_import_progress(Some(progress));
    cx.run_until_parked();
    cx.executor().advance_clock(DONE_DELAY);
    cx.run_until_parked();
}

fn runs(host: &MockUiHost) -> usize {
    let started = |call: &&HostCall| matches!(call, HostCall::RunImport(_));
    host.calls().iter().filter(started).count()
}

fn first_step(cx: &TestAppContext, import: WindowHandle<ImportWindowView>) -> Option<String> {
    import.read_view(cx, |view, _| {
        assert_eq!(view.stage(), &Stage::Choosing);
        assert!(!view.showing_done());
        view.chosen().map(|browser| browser.id.clone())
    })
}

const PARTLY: [&str; 3] = [
    "Import from Google Chrome incomplete",
    "Some of your data didn't come over. You can import again at any time.",
    "Import Again",
];

const FULL: [&str; 3] = [
    "Imported from Google Chrome",
    "You can import again at any time.",
    "Import Again",
];

#[gpui::test]
fn import_again_starts_over_and_keeps_the_result_until_a_new_import_runs(cx: &mut TestAppContext) {
    for closed in [false, true] {
        let (host, handle) = welcome(cx);
        card(cx, handle, Source::Chrome);
        let import = press_import(cx, &host, handle, "Import from Chrome");
        send(cx, import, "import:start");
        finish(cx, &host, StageState::Failed("locked".into()));
        assert_eq!(card(cx, handle, Source::Chrome), PARTLY);
        for _ in 0..2 {
            if closed && let Some(import) = import_window(cx) {
                send(cx, import, "import:done");
            }
            let import = press_import(cx, &host, handle, "Import Again");
            assert_eq!(first_step(cx, import).as_deref(), Some("chrome"));
            assert_eq!(card(cx, handle, Source::Chrome), PARTLY, "not started");
        }
        let import = import_window(cx).expect("an import window");
        send(cx, import, "import:done");
        assert_eq!(card(cx, handle, Source::Chrome), PARTLY, "never started");
        assert_eq!(runs(&host), 1);

        let import = press_import(cx, &host, handle, "Import Again");
        send(cx, import, "import:start");
        assert_eq!(runs(&host), 2);
        assert_eq!(
            card(cx, handle, Source::Chrome),
            [
                "Importing from Chrome…",
                "It runs in its own window. Carry on here.",
                ""
            ]
        );
        card(cx, handle, Source::Firefox);
        press_import(cx, &host, handle, "Import from Firefox");
        let stage = import.read_view(cx, |view, _| view.stage().clone());
        assert!(matches!(stage, Stage::Started { .. }), "{stage:?}");
        assert_eq!(
            card(cx, handle, Source::Firefox)[0],
            "Bring your stuff from Firefox"
        );
        assert_eq!(
            card(cx, handle, Source::Chrome)[0],
            "Importing from Chrome…"
        );
        finish(cx, &host, StageState::Done);
        assert_eq!(card(cx, handle, Source::Chrome), FULL);
        send(cx, import, "import:done");
        handle.with_view(cx, |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_request_right_after_an_import_finishes_stays_on_the_first_step(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    card(cx, handle, Source::Chrome);
    let import = press_import(cx, &host, handle, "Import from Chrome");
    send(cx, import, "import:start");
    let mut progress = host.import_progress().expect("a run");
    progress.stages[0].done = 8;
    progress.finished = true;
    host.set_import_progress(Some(progress));
    cx.run_until_parked();
    press_import(cx, &host, handle, "Import Again");
    cx.executor().advance_clock(DONE_DELAY);
    cx.run_until_parked();
    assert_eq!(first_step(cx, import).as_deref(), Some("chrome"));
    card(cx, handle, Source::Firefox);
    press_import(cx, &host, handle, "Import from Firefox");
    assert_eq!(first_step(cx, import).as_deref(), Some("firefox"));
    assert_eq!(
        card(cx, handle, Source::Firefox)[0],
        "Importing from Firefox…",
        "the finished import doesn't hold the next browser back"
    );
    assert_eq!(card(cx, handle, Source::Chrome)[2], "Import Again");
}

#[gpui::test]
fn an_import_that_was_already_running_is_never_shown_as_welcomes_own(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    let start = card(cx, handle, Source::Chrome);
    let shared: Arc<dyn crate::UiHost> = host.clone();
    cx.update(|cx| crate::open_import_window(shared, cx))
        .expect("import opens");
    cx.run_until_parked();
    let import = import_window(cx).expect("an import window");
    send(cx, import, "import:source:chrome");
    send(cx, import, "import:start");
    let shown = |cx: &mut TestAppContext| {
        handle.read_view(cx, |view, _| {
            let chrome = view.tiles.iter().find(|t| t.source == Source::Chrome)?;
            view.import_from(chrome).map(|p| p.run)
        })
    };
    for run in [1, 2] {
        for (source, label) in [
            (Source::Chrome, "Import from Chrome"),
            (Source::Firefox, "Import from Firefox"),
            (Source::Chrome, "Import from Chrome"),
        ] {
            let before = card(cx, handle, source);
            press_import(cx, &host, handle, label);
            assert_eq!(shown(cx), None, "{label}");
            assert_eq!(card(cx, handle, source), before, "{label}");
        }
        finish(cx, &host, StageState::Failed("locked".into()));
        assert_eq!(card(cx, handle, Source::Chrome), start, "failed");
        assert_eq!(runs(&host), run);
        send(cx, import, "import:again");
        send(cx, import, "import:start");
        assert_eq!(card(cx, handle, Source::Chrome), start, "tried again");
    }
    finish(cx, &host, StageState::Done);
    assert_eq!(card(cx, handle, Source::Chrome), start, "finished");
    send(cx, import, "import:done");
    assert_eq!(card(cx, handle, Source::Chrome), start, "closed");
    assert_eq!(runs(&host), 3);
}

#[gpui::test]
fn a_request_is_taken_when_the_other_import_ends_just_before_it(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    let shared: Arc<dyn crate::UiHost> = host.clone();
    cx.update(|cx| crate::open_import_window(shared, cx))
        .expect("import opens");
    cx.run_until_parked();
    let import = import_window(cx).expect("an import window");
    send(cx, import, "import:source:firefox");
    send(cx, import, "import:start");
    let mut progress = host.import_progress().expect("a run");
    progress.finished = true;
    host.set_import_progress(Some(progress));
    handle.with_view(cx, |view, _, cx| view.open_import(Source::Chrome, cx));
    cx.run_until_parked();
    assert_eq!(first_step(cx, import).as_deref(), Some("chrome"));
    send(cx, import, "import:start");
    finish(cx, &host, StageState::Done);
    assert_eq!(
        card(cx, handle, Source::Chrome)[0],
        "Imported from Google Chrome"
    );
}

#[gpui::test]
fn a_request_ends_with_the_import_window_that_took_it(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    let start = card(cx, handle, Source::Chrome);
    let import = press_import(cx, &host, handle, "Import from Chrome");
    send(cx, import, "import:done");
    let shared: Arc<dyn crate::UiHost> = host.clone();
    cx.update(|cx| crate::open_import_window(shared, cx))
        .expect("import opens");
    cx.run_until_parked();
    let import = import_window(cx).expect("an import window");
    for _ in 0..2 {
        send(cx, import, "import:source:chrome");
        send(cx, import, "import:start");
        finish(cx, &host, StageState::Failed("locked".into()));
        assert_eq!(card(cx, handle, Source::Chrome), start);
        send(cx, import, "import:again");
    }
}

#[gpui::test]
fn welcomes_own_import_still_counts_when_asked_again_while_it_runs(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    card(cx, handle, Source::Chrome);
    let import = press_import(cx, &host, handle, "Import from Chrome");
    send(cx, import, "import:start");
    handle.with_view(cx, |view, _, cx| view.open_import(Source::Chrome, cx));
    cx.run_until_parked();
    assert_eq!(
        card(cx, handle, Source::Chrome)[0],
        "Importing from Chrome…"
    );
    finish(cx, &host, StageState::Done);
    send(cx, import, "import:done");
    assert_eq!(card(cx, handle, Source::Chrome), FULL);
    assert_eq!(runs(&host), 1);
}

#[gpui::test]
fn an_engine_taken_from_an_import_leaves_the_first_one_on_offer(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    use_own_engine(&host);
    cx.run_until_parked();
    card(cx, handle, Source::Chrome);
    let import = press_import(cx, &host, handle, "Import from Chrome");
    send(cx, import, "import:start");
    let mut progress = host.import_progress().expect("a run");
    progress.search_engine = Some(EngineNotice {
        name: "Wiki".into(),
        offered: true,
        failure: None,
        choice: EngineChoice::Custom {
            name: "Wiki".into(),
            keyword: "wiki".into(),
            url: "https://wiki.example/?q=%s".into(),
        },
    });
    host.set_import_progress(Some(progress));
    finish(cx, &host, StageState::Done);
    send(cx, import, "import:useEngine");
    send(cx, import, "import:done");
    let taken = host.store().snapshot().settings.search_engine.clone();
    assert!(taken != "docs" && taken != "google", "{taken}");
    show_question(cx, handle, QuestionId::Engine);
    for (tile, chosen) in [("Docs", "docs"), ("Wiki", &taken), ("Docs", "docs")] {
        assert!(press(cx, handle.into(), Role::RadioButton, tile), "{tile}");
        let picked = handle.read_view(cx, |view, _| {
            view.flow.resolve_str("searchEngine", &view.context())
        });
        assert_eq!(picked, chosen);
    }
    handle.with_view(cx, |view, window, cx| view.forward(window, cx));
    assert_eq!(host.store().snapshot().settings.search_engine, "docs");

    let mut engines = host.store().snapshot().settings.to_value()["customSearchEngines"].take();
    engines
        .as_array_mut()
        .expect("a list of engines")
        .retain(|engine| engine["id"] == "docs");
    host.dispatch(ardia_state::Action::UpdateSettings {
        patch: ardia_state::settings::SettingsPatch::new().set("customSearchEngines", engines),
        from_sync: false,
    });
    cx.run_until_parked();
    show_question(cx, handle, QuestionId::Engine);
    assert!(!press(cx, handle.into(), Role::RadioButton, "Wiki"));
}

#[gpui::test]
fn a_result_shows_only_on_the_browser_it_came_from(cx: &mut TestAppContext) {
    let start = |name: &str| {
        [
            format!("Bring your stuff from {name}"),
            "Bookmarks, history, passwords and tabs.".to_owned(),
            format!("Import from {name}"),
        ]
    };
    for history in [StageState::Failed("locked".into()), StageState::Done] {
        let (host, handle) = welcome(cx);
        card(cx, handle, Source::Chrome);
        let import = press_import(cx, &host, handle, "Import from Chrome");
        send(cx, import, "import:source:firefox");
        send(cx, import, "import:start");
        assert_eq!(card(cx, handle, Source::Chrome), start("Chrome"));
        assert_eq!(
            card(cx, handle, Source::Firefox)[0],
            "Importing from Firefox…"
        );
        finish(cx, &host, history.clone());
        send(cx, import, "import:done");
        let firefox = match history {
            StageState::Done => FULL,
            _ => PARTLY,
        }
        .map(|text| text.replace("Google Chrome", "Firefox"));
        assert_eq!(card(cx, handle, Source::Chrome), start("Chrome"));
        assert_eq!(card(cx, handle, Source::Firefox), firefox);
        let import = press_import(cx, &host, handle, "Import Again");
        assert_eq!(first_step(cx, import).as_deref(), Some("firefox"));

        send(cx, import, "import:source:opera");
        send(cx, import, "import:start");
        finish(cx, &host, StageState::Done);
        send(cx, import, "import:done");
        assert_eq!(card(cx, handle, Source::Chrome), start("Chrome"));
        assert_eq!(card(cx, handle, Source::Firefox), firefox);
        handle.with_view(cx, |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_result_shows_on_a_browser_whose_app_is_gone(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    host.set_import_browsers(Some(vec![
        browser("chrome", "Google Chrome"),
        browser("firefox", "Firefox"),
        browser("edge", "Microsoft Edge"),
    ]));
    cx.run_until_parked();
    let on_a_mac = |cx: &mut TestAppContext, source: Source| {
        handle.with_view(cx, |view, _, _| {
            let chrome = |app: &str| app == "/Applications/Google Chrome.app";
            view.tiles = source_tiles_on(true, chrome, &[]);
        });
        card(cx, handle, source)
    };
    on_a_mac(cx, Source::Chrome);
    let import = press_import(cx, &host, handle, "Import from Chrome");
    for (id, tile, busy, name) in [
        ("firefox", Source::Firefox, "Firefox", "Firefox"),
        ("edge", Source::Brave, "Brave or Edge", "Microsoft Edge"),
    ] {
        on_a_mac(cx, tile);
        let offer = format!("Import from {busy}");
        assert!(!press(cx, handle.into(), Role::Button, &offer), "{offer}");
        send(cx, import, "import:again");
        send(cx, import, &format!("import:source:{id}"));
        send(cx, import, "import:start");
        assert_eq!(on_a_mac(cx, tile)[0], format!("Importing from {busy}…"));
        finish(cx, &host, StageState::Failed("locked".into()));
        let shown = PARTLY.map(|text| text.replace("Google Chrome", name));
        assert_eq!(on_a_mac(cx, tile), shown);
        assert_eq!(
            on_a_mac(cx, Source::Chrome)[0],
            "Bring your stuff from Chrome"
        );
        on_a_mac(cx, tile);
        press_import(cx, &host, handle, "Import Again");
        assert_eq!(first_step(cx, import).as_deref(), Some(id));
        assert_eq!(on_a_mac(cx, tile), shown, "not started again");
    }
}

#[gpui::test]
fn a_second_import_waits_its_own_time_before_it_shows_its_result(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    card(cx, handle, Source::Chrome);
    let mut import = press_import(cx, &host, handle, "Import from Chrome");
    let mut shown = Vec::new();
    for again in [true, false] {
        send(cx, import, "import:start");
        let mut progress = host.import_progress().expect("a run");
        progress.finished = true;
        host.set_import_progress(Some(progress));
        for _ in 0..2 {
            cx.run_until_parked();
            shown.push(import.read_view(cx, |view, _| view.showing_done()));
            cx.executor().advance_clock(DONE_DELAY / 2);
            if again {
                card(cx, handle, Source::Chrome);
                import = press_import(cx, &host, handle, "Import Again");
                break;
            }
        }
    }
    cx.run_until_parked();
    shown.push(import.read_view(cx, |view, _| view.showing_done()));
    assert_eq!(shown, [false, false, false, true]);
}

#[gpui::test]
fn a_file_import_started_while_the_last_one_finishes_shows_its_result(cx: &mut TestAppContext) {
    for problem in [None, Some("Not a zip file")] {
        let (host, handle) = welcome(cx);
        card(cx, handle, Source::Chrome);
        let import = press_import(cx, &host, handle, "Import from Chrome");
        let first = if problem.is_some() {
            "import:safariFile:/exports/Broken.zip"
        } else {
            "import:start"
        };
        for (command, problem) in [(first, problem), ("import:safariFile:/exports/a.zip", None)] {
            send(cx, import, command);
            let mut progress = host.import_progress().expect("a run");
            progress.finished = true;
            progress.error = problem.map(str::to_owned);
            host.set_import_progress(Some(progress));
            cx.run_until_parked();
            assert!(!import.read_view(cx, |view, _| view.showing_done()));
        }
        cx.executor().advance_clock(DONE_DELAY);
        cx.run_until_parked();
        assert!(import.read_view(cx, |view, _| view.showing_done()));
        send(cx, import, "import:done");
        handle.with_view(cx, |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_safari_import_to_try_again_never_reads_as_incomplete(cx: &mut TestAppContext) {
    for (done, title, again) in [
        (false, "Bring your stuff from Safari", "Import from Safari"),
        (true, "Import from Safari incomplete", "Import Again"),
    ] {
        let (host, handle) = welcome(cx);
        let on_a_mac = |cx: &mut TestAppContext| {
            handle.with_view(cx, |view, _, _| {
                let safari = |app: &str| app.ends_with("/Safari.app");
                view.tiles = source_tiles_on(true, safari, &[]);
            });
            card(cx, handle, Source::Safari)[0].clone()
        };
        assert_eq!(on_a_mac(cx), "Bring your stuff from Safari");
        let import = press_import(cx, &host, handle, "Import from Safari");
        let fail = |cx: &mut TestAppContext, done: bool| {
            send(cx, import, "import:safariFile:/exports/Broken.zip");
            let mut progress = host.import_progress().expect("a run");
            if done {
                progress.stages[0].state = StageState::Done;
            }
            progress.fail("Not a zip file".to_owned());
            host.set_import_progress(Some(progress));
            cx.run_until_parked();
            assert!(import.read_view(cx, |view, _| matches!(
                view.stage(),
                Stage::Safari { error: Some(_) }
            )));
        };
        fail(cx, done);
        if !done {
            assert_eq!(on_a_mac(cx), "Importing from Safari…");
        }
        send(cx, import, "import:done");
        assert_eq!(on_a_mac(cx), title);

        let import = press_import(cx, &host, handle, again);
        send(cx, import, "import:safariFile:/exports/Safari.zip");
        let mut progress = host.import_progress().expect("a run");
        progress.finished = true;
        host.set_import_progress(Some(progress));
        cx.run_until_parked();
        assert_eq!(on_a_mac(cx), "Imported from Safari");
        send(cx, import, "import:safariFile:/exports/Broken.zip");
        let mut progress = host.import_progress().expect("a run");
        progress.fail("Not a zip file".to_owned());
        host.set_import_progress(Some(progress));
        cx.run_until_parked();
        assert_eq!(on_a_mac(cx), "Imported from Safari", "the good one stays");
        send(cx, import, "import:done");
        handle.with_view(cx, |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_cancelled_safari_import_reads_as_incomplete(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    let on_a_mac = |cx: &mut TestAppContext| {
        handle.with_view(cx, |view, _, _| {
            let safari = |app: &str| app.ends_with("/Safari.app");
            view.tiles = source_tiles_on(true, safari, &[]);
        });
        card(cx, handle, Source::Safari)[0].clone()
    };
    for (button, cancelled, title) in [
        ("Import from Safari", true, "Import from Safari incomplete"),
        ("Import Again", false, "Imported from Safari"),
        ("Import Again", true, "Import from Safari incomplete"),
    ] {
        on_a_mac(cx);
        let import = press_import(cx, &host, handle, button);
        send(cx, import, "import:safariFile:/exports/Safari.zip");
        let mut progress = host.import_progress().expect("a run");
        if cancelled {
            progress.fail(CANCELLED.to_owned());
        } else {
            progress.finished = true;
        }
        host.set_import_progress(Some(progress));
        send(cx, import, "import:cancel");
        assert!(import_window(cx).is_none(), "the window closed");
        assert_eq!(on_a_mac(cx), title);
    }
}

fn no_english(text: &str) {
    let mut rest = text.to_owned();
    for name in ["Google Chrome", "Chrome", "Windows", "Mac", "Cookie"] {
        rest = rest.replace(name, "");
    }
    assert!(!text.is_empty());
    assert!(!rest.contains(|c: char| c.is_ascii_alphabetic()), "{text}");
}

#[gpui::test]
fn what_welcome_says_after_an_import_is_in_chinese_when_ardia_is(cx: &mut TestAppContext) {
    with_locale(Locale::SimplifiedChinese, || {
        let (host, handle) = welcome(cx);
        host.dispatch(ardia_state::Action::UpdateSettings {
            patch: ardia_state::settings::SettingsPatch::new().set("language", "zh-Hans"),
            from_sync: false,
        });
        cx.run_until_parked();
        handle.with_view(cx, |view, _, cx| view.open_import(Source::Chrome, cx));
        for (run, done, last) in [
            (1, 1, StageState::Done),
            (2, 5, StageState::Failed("locked".into())),
            (3, 0, StageState::Done),
        ] {
            let kinds = crate::import::KIND_ORDER.into_iter().chain(["cards"]);
            let stages = kinds.map(|key| {
                let mut stage = ImportStage::new(key, key);
                stage.done = done;
                stage.state = StageState::Done;
                stage
            });
            let mut progress = ImportProgress::new(run, "Google Chrome", stages.collect());
            progress.source_id = "chrome".into();
            progress.stages[10].state = last;
            progress.finished = true;
            host.set_import_progress(Some(progress));
            cx.run_until_parked();
            for text in card(cx, handle, Source::Chrome) {
                no_english(&text);
            }
        }
        for layout in [TabLayout::Sidebar, TabLayout::Top] {
            let window = host.store().snapshot().main_window_for(None).cloned();
            host.dispatch(ardia_state::Action::SetTabLayout { window, layout });
            cx.run_until_parked();
            let labels = handle.read_view(cx, |view, _| view.outro_shortcuts());
            labels.iter().for_each(|(_, label)| no_english(label));
        }
        let settings = patch(&[("appearance", serde_json::json!("auto"))]);
        let choices = crate::onboarding::setup_code::SetupChoices {
            settings,
            ..Default::default()
        };
        for line in crate::onboarding::setup_code::describe(&choices) {
            no_english(crate::i18n::tr(&line));
        }
        for platform in [Platform::Mac, Platform::Windows, Platform::Linux] {
            for key in [
                auto_appearance(platform, true),
                auto_appearance(platform, false),
                appearance_follows(platform),
            ] {
                no_english(crate::i18n::t(key));
            }
            if !platform.is_mac() {
                let stops = crate::onboarding::tour::stops(None, platform);
                let last = &stops.last().expect("a last card").body;
                no_english(&last.replace("Ctrl", "").replace("Tool Tour", ""));
            }
        }
    });
}

#[gpui::test]
fn the_card_says_incomplete_exactly_when_the_import_window_shows_a_shortfall(
    cx: &mut TestAppContext,
) {
    let failed = StageState::Failed("locked".into());
    for (history, error, note, complete) in [
        (StageState::Done, None, None, true),
        (failed.clone(), None, None, false),
        (failed, Some(CANCELLED), None, false),
        (StageState::Done, Some("disk full"), None, false),
        (StageState::Done, None, Some("2 cards stayed."), false),
    ] {
        let (host, handle) = welcome(cx);
        card(cx, handle, Source::Chrome);
        let import = press_import(cx, &host, handle, "Import from Chrome");
        send(cx, import, "import:start");
        let mut progress = host.import_progress().expect("a run");
        progress.error = error.map(str::to_owned);
        progress.notes.extend(note.map(str::to_owned));
        host.set_import_progress(Some(progress.clone()));
        assert_eq!(imported(&progress), None, "still running");
        finish(cx, &host, history);
        let mut window = gpui::VisualTestContext::from_window(import.into(), cx);
        let shows_failure = window.debug_bounds("import-again").is_some();
        let shows_note = window.debug_bounds("import-notes").is_some();
        assert_eq!(
            !shows_failure && !shows_note,
            complete,
            "{error:?} {note:?}"
        );
        let expected = if complete { FULL } else { PARTLY };
        assert_eq!(card(cx, handle, Source::Chrome), expected);
        send(cx, import, "import:done");
        handle.with_view(cx, |_, window, _| window.remove_window());
        cx.run_until_parked();
    }
}

#[gpui::test]
fn an_import_window_that_never_opened_leaves_welcome_ready_and_unclaimed(cx: &mut TestAppContext) {
    let (host, handle) = welcome(cx);
    let start = card(cx, handle, Source::Chrome);
    let shared: Arc<dyn crate::UiHost> = host.clone();
    for _ in 0..2 {
        assert!(press(cx, handle.into(), Role::Button, "Import from Chrome"));
        cx.run_until_parked();
        cx.simulate_refused_windows(1);
        let opened = cx.update(|cx| crate::open_import_window(shared.clone(), cx));
        assert!(opened.is_err());
        cx.update(crate::import::drop_untaken_request);
        cx.run_until_parked();
        assert_eq!(card(cx, handle, Source::Chrome), start);
    }
    cx.update(|cx| crate::open_import_window(shared, cx))
        .expect("import opens from Settings");
    cx.run_until_parked();
    let import = import_window(cx).expect("an import window");
    send(cx, import, "import:source:chrome");
    send(cx, import, "import:start");
    assert_eq!(card(cx, handle, Source::Chrome), start, "running");
    finish(cx, &host, StageState::Done);
    assert_eq!(card(cx, handle, Source::Chrome), start, "finished");
    send(cx, import, "import:done");
    assert_eq!(card(cx, handle, Source::Chrome), start, "closed");
}
