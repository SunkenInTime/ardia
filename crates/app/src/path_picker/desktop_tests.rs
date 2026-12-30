use crate::coordinator::{AppCoordinator, CoordinatorConfig, ShellEffect};
use crate::path_picker::PathRequest;
use engine::{BrowserEngine, MockBrowserEngine};
use futures::executor::block_on;
use state::WindowId;
use std::path::PathBuf;
use std::sync::Arc;

fn app(background: bool) -> Arc<AppCoordinator> {
    let store = Arc::new(crate::test_fixtures::fresh_store(
        state::ids::IdGen::with_launch("pickers"),
    ));
    let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
    let config = CoordinatorConfig {
        background,
        ..CoordinatorConfig::default()
    };
    let app = AppCoordinator::new(store, engine, config);
    app.start();
    app.poll_parked();
    app.take_effects();
    app
}

fn asked_paths(app: &AppCoordinator) -> Vec<(u64, PathRequest)> {
    app.take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            ShellEffect::ChoosePath { id, request } => Some((id, request)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_picker_asks_the_shell_and_hands_back_what_was_chosen() {
    let app = app(false);
    let mut reply = app.choose_path(PathRequest::save("Ardia Bookmarks.html"));
    let asked = asked_paths(&app);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let (id, request) = asked[0].clone();
    assert_eq!(request, PathRequest::save("Ardia Bookmarks.html"));
    assert!(app.pending_path_picker(id));
    assert_eq!(reply.try_recv(), Ok(None));
    app.answer_path_picker(id, Ok(Some(PathBuf::from("Ardia Bookmarks.html"))));
    assert!(!app.pending_path_picker(id));
    assert_eq!(
        block_on(reply),
        Ok(Ok(Some(PathBuf::from("Ardia Bookmarks.html"))))
    );
}

#[test]
fn a_hidden_instance_cancels_its_pickers_instead_of_showing_them() {
    let app = app(true);
    let reply = app.choose_path(PathRequest::OpenFolder);
    assert!(asked_paths(&app).is_empty());
    assert_eq!(block_on(reply), Ok(Ok(None)));
}

fn asked_files(app: &AppCoordinator) -> Vec<(Option<WindowId>, bool)> {
    app.take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            ShellEffect::ChooseFilesToOpen { ask, private } => {
                Some((ask.window().cloned(), private))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn open_file_asks_the_shell_for_files_and_not_the_engine() {
    let app = app(false);
    let window = WindowId::new("w");
    app.choose_files_to_open(Some(window.clone())).unwrap();
    assert_eq!(asked_files(&app), [(Some(window), false)]);
    app.run_command("openFile", None).unwrap();
    assert_eq!(asked_files(&app).len(), 1);
}

#[test]
fn open_file_again_waits_for_the_open_dialog_and_works_after_its_answer() {
    let app = app(false);
    let (one, other) = (WindowId::new("one"), WindowId::new("other"));
    app.choose_files_to_open(Some(one.clone())).unwrap();
    let open = app.take_effects();
    app.choose_files_to_open(Some(one.clone())).unwrap();
    assert!(asked_files(&app).is_empty(), "its dialog is still open");
    app.choose_files_to_open(Some(other.clone())).unwrap();
    assert_eq!(asked_files(&app), [(Some(other), false)]);
    drop(open);
    app.choose_files_to_open(Some(one.clone())).unwrap();
    assert_eq!(asked_files(&app), [(Some(one), false)]);
}

#[test]
fn a_hidden_instance_says_why_open_file_shows_nothing() {
    let app = app(true);
    assert!(app.choose_files_to_open(None).is_err());
    assert!(asked_files(&app).is_empty());
}

#[test]
fn a_confirmation_asked_by_window_id_shows_a_prompt_and_waits_for_it() {
    let app = app(false);
    let window = WindowId::new("w");
    let question = ui::Confirmation {
        title: "Delete from History?".to_owned(),
        message: "This can't be undone.".to_owned(),
        confirm: "Delete".to_owned(),
        destructive: true,
    };
    for chose in [true, false] {
        let mut reply = app.ask_in_window(&window, question.clone());
        let confirms: Vec<_> = app
            .take_effects()
            .into_iter()
            .filter_map(|effect| match effect {
                ShellEffect::Confirm(request) => Some(request),
                _ => None,
            })
            .collect();
        assert_eq!(confirms.len(), 1, "{confirms:?}");
        assert_eq!(confirms[0].window, Some(window.clone()));
        assert_eq!(confirms[0].title, question.title);
        assert_eq!(confirms[0].confirm, question.confirm);
        assert_eq!(confirms[0].cancel, "Cancel");
        assert!(confirms[0].destructive);
        let shown = confirms[0].prompt();
        assert_eq!(shown.level, gpui::PromptLevel::Critical);
        assert_eq!(shown.detail, Some("This can't be undone."));
        assert_eq!(
            shown.buttons,
            [
                gpui::PromptButton::ok("Delete"),
                gpui::PromptButton::cancel("Cancel")
            ]
        );
        assert_eq!(gpui::default_prompt_answer(shown.level, &shown.buttons), 1);
        app.poll_parked();
        assert_eq!(reply.try_recv(), Ok(None));
        app.answer_confirm(confirms[0].id, chose);
        app.poll_parked();
        assert_eq!(reply.try_recv(), Ok(Some(chose)));
    }
}

#[test]
fn a_confirmation_with_no_window_to_ask_in_keeps_its_unshown_answer() {
    let app = app(false);
    let question = ui::Confirmation {
        title: "Remove?".to_owned(),
        message: String::new(),
        confirm: "Remove".to_owned(),
        destructive: false,
    };
    let window = WindowId::new("gone");
    let mut unless = app.ask_in_window_unless_unshown(&window, question.clone(), "Cancel", true);
    let mut seen = app.ask_in_window_seen(&window, question);
    let asked: Vec<_> = app
        .take_effects()
        .into_iter()
        .filter_map(|effect| match effect {
            ShellEffect::Confirm(request) => Some(request),
            _ => None,
        })
        .collect();
    for request in &asked {
        let shown = request.prompt();
        assert_eq!(shown.level, gpui::PromptLevel::Warning);
        assert_eq!(shown.detail, None);
    }
    let ids: Vec<u64> = asked.iter().map(|request| request.id).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    for id in ids {
        app.unanswered_confirm(id);
    }
    app.poll_parked();
    assert_eq!(unless.try_recv(), Ok(Some(true)));
    assert_eq!(seen.try_recv(), Ok(Some(None)));
}

#[test]
fn a_hidden_instance_answers_window_confirmations_without_a_prompt() {
    let app = app(true);
    let question = ui::Confirmation {
        title: "Remove?".to_owned(),
        message: String::new(),
        confirm: "Remove".to_owned(),
        destructive: false,
    };
    let reply = app.ask_in_window_unless_unshown(&WindowId::new("w"), question, "Cancel", true);
    assert!(
        !app.take_effects()
            .iter()
            .any(|effect| matches!(effect, ShellEffect::Confirm(_)))
    );
    assert_eq!(block_on(reply), Ok(true));
}

#[test]
fn a_question_nobody_waits_for_any_more_is_withdrawn() {
    let app = app(false);
    let question = ui::Confirmation {
        title: "Remove?".to_owned(),
        message: String::new(),
        confirm: "Remove".to_owned(),
        destructive: true,
    };
    let reply = app.ask_in_window_seen(&WindowId::new("w"), question);
    let id = app
        .take_effects()
        .into_iter()
        .find_map(|effect| match effect {
            ShellEffect::Confirm(request) => Some(request.id),
            _ => None,
        })
        .expect("a question for the shell");
    app.poll_parked();
    assert!(app.confirm_wanted(id));
    drop(reply);
    app.poll_parked();
    assert!(!app.confirm_wanted(id));
    block_on(app.confirm_unwanted(id));
}

#[test]
fn a_bookmark_export_to_a_slow_drive_never_holds_the_main_thread() {
    use crate::path_picker::slow_file_tests::SlowFile;
    use state::Action;
    use ui::settings::data::SettingsCall;
    const PAGE: &str = "https://exported.example/";
    let app = app(false);
    let state = app.store().snapshot();
    let (profile, window) = (state.last_active_profile(), state.window_order[0].clone());
    app.dispatch_quietly(Action::AddBookmark {
        profile: profile.clone(),
        parent: None,
        title: "Exported".into(),
        url: PAGE.into(),
    });
    for from_settings in [false, true] {
        let mut reply = if from_settings {
            Some(app.run_settings_call(SettingsCall::ExportBookmarks(profile.clone())))
        } else {
            app.export_bookmarks_of(&window, &profile);
            None
        };
        app.poll_parked();
        let (id, _) = asked_paths(&app).remove(0);
        let file = SlowFile::new();
        let release = file.hold();
        let path = file.path();
        app.answer_path_picker(id, Ok(Some(path.clone())));
        app.poll_parked();
        assert!(file.scheduled(), "the bookmark write was never scheduled");
        release.send(()).expect("release bookmark export");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            app.poll_parked();
            let done = match reply.as_mut() {
                Some(reply) => match reply.try_recv().unwrap() {
                    Some(answer) => {
                        assert_eq!(answer.unwrap()["path"], *path.to_string_lossy());
                        true
                    }
                    None => false,
                },
                None => {
                    format!("{:?}", app.store().snapshot().windows).contains("Bookmarks exported")
                }
            };
            if done {
                break;
            }
            assert!(std::time::Instant::now() < end, "the export never ended");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(
            file.contents().contains(PAGE),
            "from settings: {from_settings}"
        );
    }
}
