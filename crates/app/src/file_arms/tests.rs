use std::collections::HashSet;

use serde_json::{Value, json};
use state::BrowserState;
use state::downloads::Download;
use state::persistence::session::{LoadOptions, SessionData};

use super::*;

const T0: f64 = 1_795_000_000.0;

struct Scratch {
    _dir: tempfile::TempDir,
    root: String,
}

impl Scratch {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("dir");
        let root = paths::resolved(&dir.path().to_string_lossy()).expect("root");
        Self { _dir: dir, root }
    }

    fn path(&self, name: &str) -> String {
        join(&self.root, name)
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.path(name);
        std::fs::write(&path, text).expect("write");
        path
    }

    fn uploads(&self) -> String {
        self.path("file-arms")
    }
}

fn spec(id: &str, kind: Kind, tab: Option<&str>, paths: &[&str], once: bool) -> Spec {
    Spec {
        id: id.into(),
        kind,
        tab: tab.map(str::to_owned),
        window: tab.map(|_| "w1".to_owned()),
        document: tab.map(|_| Document {
            engine_tab: 1,
            count: 1,
            origin: "https://a.example".into(),
        }),
        paths: paths.iter().map(|p| (*p).to_owned()).collect(),
        once,
        seconds: DEFAULT_ARM_SECONDS,
        engine_profile: None,
        profile_dir: None,
        before: HashSet::new(),
        consent: None,
    }
}

fn arm(arms: &FileArms, scratch: &Scratch, spec: Spec, now: f64) -> Result<Value, Refusal> {
    let staged = stage(spec, Some(&scratch.uploads()))?;
    arms.register(staged, arms.generation(), now).finish().0
}

fn download(id: &str, path: &str, state: &str, start_ms: Option<f64>) -> Download {
    serde_json::from_value(json!({
        "id": id,
        "url": "https://files.example/a.zip",
        "filename": last_of(path),
        "path": path,
        "state": state,
        "received": 5,
        "total": 5,
        "startTime": start_ms,
    }))
    .expect("download")
}

fn view(arms: &FileArms, id: &str, now: f64) -> Value {
    let only = [id.to_owned()];
    arms.list(Some(&only), now)
        .finish()
        .0
        .into_iter()
        .next()
        .expect("listed")
}

fn upload_ask() -> PanelAsk {
    PanelAsk {
        save: false,
        multiple: false,
        files: true,
        message: false,
        accessory: false,
        name: String::new(),
    }
}

#[test]
fn hostile_paths_are_refused_before_any_file_is_touched() {
    let scratch = Scratch::new();
    let mut refused = 0;
    for raw in crate::control_ops::tests::shared_hostile_raw() {
        let Ok(Value::String(value)) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        match paths::path_problem(&value) {
            Some(_) => refused += 1,
            None => {
                assert!(value.starts_with('/'), "{value:?}");
                assert!(!value.contains(['\0', '\r', '\n']), "{value:?}");
                assert!(
                    !value.split('/').any(|p| p == "." || p == ".."),
                    "{value:?}"
                );
                assert!(value.len() <= MAX_PATH_BYTES);
                let made = stage(
                    spec("f-1", Kind::Upload, Some("t1"), &[&value], true),
                    Some(&scratch.uploads()),
                );
                if let Ok(made) = &made {
                    assert!(
                        made.staged
                            .iter()
                            .all(|copy| copy.starts_with(&scratch.uploads())),
                        "a plain path is only ever copied into Ardia's own folder"
                    );
                }
            }
        }
    }
    assert!(refused > 10, "the corpus exercised the guard ({refused})");
    for value in ["", "~/x", "../x", "/a/../b", "/a\nb", "rel"] {
        assert!(paths::path_problem(value).is_some(), "{value:?}");
    }
}

#[test]
fn a_second_upload_arm_in_one_tab_is_refused_and_names_the_first() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let a = scratch.file("a.txt", "a");
    let first = arm(
        &arms,
        &scratch,
        spec("f-a1", Kind::Upload, Some("t1"), &[&a], true),
        T0,
    )
    .expect("armed");
    assert_eq!(first["state"], "armed");
    assert_eq!(first["chosen"], json!([]));
    assert_eq!(first["expiresAt"], json!((T0 + 120.0) * 1000.0));
    let again = arm(
        &arms,
        &scratch,
        spec("f-a2", Kind::Upload, Some("t1"), &[&a], true),
        T0,
    );
    let busy = again.expect_err("refused");
    assert_eq!(busy.reason, "tabBusy");
    assert_eq!(busy.arm.as_deref(), Some("f-a1"));
    assert!(
        !std::path::Path::new(&join(&scratch.uploads(), "f-a2")).exists(),
        "the refused arm's copies are gone"
    );
    arm(
        &arms,
        &scratch,
        spec("f-a3", Kind::Upload, Some("t2"), &[&a], true),
        T0,
    )
    .expect("a sibling tab in the same window arms on its own");
}

#[test]
fn an_upload_arm_needs_the_tabs_committed_document() {
    let scratch = Scratch::new();
    let a = scratch.file("a.txt", "a");
    for document in [
        None,
        Some(Document {
            engine_tab: 1,
            count: 1,
            origin: String::new(),
        }),
    ] {
        let mut made = spec("f-b1", Kind::Upload, Some("t1"), &[&a], true);
        made.document = document;
        let refused = stage(made, Some(&scratch.uploads()));
        assert_eq!(refused.err().map(|r| r.reason), Some("noTab".into()));
    }
}

#[test]
fn an_upload_arm_ends_once_its_tab_shows_another_document_or_unbinds() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let a = scratch.file("a.txt", "a");
    arm(
        &arms,
        &scratch,
        spec("f-c1", Kind::Upload, Some("t1"), &[&a], true),
        T0,
    )
    .expect("armed");
    assert!(arms.watches_documents());
    arms.end_for_new_documents(&|_| Some((1, 1)), T0).finish();
    assert_eq!(view(&arms, "f-c1", T0)["state"], "armed");
    arms.end_for_new_documents(&|tab| (tab == "t1").then_some((1, 2)), T0 + 1.0)
        .finish();
    let shown = view(&arms, "f-c1", T0 + 1.0);
    assert_eq!(shown["state"], "cleared");
    assert_eq!(shown["reason"], "navigated");
    assert!(!arms.watches_documents());
    assert!(
        !std::path::Path::new(&join(&scratch.uploads(), "f-c1")).exists(),
        "an unused arm's copies go with it"
    );

    arm(
        &arms,
        &scratch,
        spec("f-c2", Kind::Upload, Some("t1"), &[&a], true),
        T0 + 2.0,
    )
    .expect("armed");
    arms.end_for_new_documents(&|_| None, T0 + 3.0).finish();
    assert_eq!(view(&arms, "f-c2", T0 + 3.0)["state"], "cleared");
    assert_eq!(view(&arms, "f-c2", T0 + 3.0)["reason"], "navigated");

    arm(
        &arms,
        &scratch,
        spec("f-c3", Kind::Upload, Some("t1"), &[&a], true),
        T0 + 4.0,
    )
    .expect("armed");
    arms.end_for_new_documents(&|_| Some((2, 1)), T0 + 5.0)
        .finish();
    assert_eq!(view(&arms, "f-c3", T0 + 5.0)["state"], "cleared");
    assert_eq!(view(&arms, "f-c3", T0 + 5.0)["reason"], "navigated");
}

#[test]
fn chooser_enforces_engine_tab_window_and_folder_contract() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let a = scratch.file("a.txt", "a");
    let store = state::BrowserStore::in_memory(
        BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 0),
        state::ids::IdGen::with_launch("arms"),
    );
    store
        .dispatch(state::actions::Action::OpenWindow {
            kind: state::windows::WindowKind::Main,
            profile: None,
            url: Some("https://a.example/".into()),
            frame: None,
        })
        .expect("window");
    let state = store.snapshot();
    let win_id = state.window_order[0].as_str().to_owned();
    let tab_id = state.window(&win_id).expect("window").tab_ids[0]
        .as_str()
        .to_owned();
    let tab_spec = |id: &str| {
        let mut s = spec(id, Kind::Upload, Some(&tab_id), &[&a], true);
        s.window = Some(win_id.clone());
        s
    };
    arm(&arms, &scratch, tab_spec("f-e1"), T0).expect("armed");
    let replaced = arms
        .answer_chooser(
            &state,
            &Chooser {
                tab: &tab_id,
                engine_tab: 2,
                window: Some(&win_id),
                multiple: false,
                files: true,
                origin: "https://a.example",
                documents: 1,
            },
            T0,
        )
        .finish()
        .0;
    assert_eq!(replaced, None);
    assert_eq!(view(&arms, "f-e1", T0)["state"], "cleared");
    assert_eq!(view(&arms, "f-e1", T0)["reason"], "navigated");

    arm(&arms, &scratch, tab_spec("f-e2"), T0 + 1.0).expect("armed");
    let moved = arms
        .answer_chooser(
            &state,
            &Chooser {
                tab: &tab_id,
                engine_tab: 1,
                window: Some("other-window"),
                multiple: false,
                files: true,
                origin: "https://a.example",
                documents: 1,
            },
            T0 + 1.0,
        )
        .finish()
        .0;
    assert_eq!(moved, None);
    assert_eq!(view(&arms, "f-e2", T0 + 1.0)["state"], "cleared");
    assert_eq!(view(&arms, "f-e2", T0 + 1.0)["reason"], "tabMoved");

    arm(&arms, &scratch, tab_spec("f-e2b"), T0 + 1.5).expect("armed");
    let unmapped = arms
        .answer_chooser(
            &state,
            &Chooser {
                tab: &tab_id,
                engine_tab: 1,
                window: None,
                multiple: false,
                files: true,
                origin: "https://a.example",
                documents: 1,
            },
            T0 + 1.5,
        )
        .finish()
        .0;
    assert_eq!(unmapped, None);
    assert_eq!(view(&arms, "f-e2b", T0 + 1.5)["state"], "cleared");
    assert_eq!(view(&arms, "f-e2b", T0 + 1.5)["reason"], "tabMoved");

    arm(&arms, &scratch, tab_spec("f-e3"), T0 + 2.0).expect("armed");
    let folder = arms
        .answer_chooser(
            &state,
            &Chooser {
                tab: &tab_id,
                engine_tab: 1,
                window: Some(&win_id),
                multiple: false,
                files: false,
                origin: "https://a.example",
                documents: 1,
            },
            T0 + 2.0,
        )
        .finish()
        .0;
    assert_eq!(folder, Some(None));
    assert_eq!(view(&arms, "f-e3", T0 + 2.0)["state"], "failed");
    assert_eq!(view(&arms, "f-e3", T0 + 2.0)["reason"], "wantsFolder");
}

#[test]
fn at_most_sixteen_arms_wait_and_control_going_off_refuses_a_staging_arm() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    for n in 0..MAX_ARMS {
        let folder = scratch.path(&format!("d{n}"));
        std::fs::create_dir(&folder).expect("dir");
        arm(
            &arms,
            &scratch,
            spec(&format!("f-{n:x}"), Kind::Download, None, &[&folder], false),
            T0,
        )
        .expect("armed");
    }
    let last = scratch.path("last");
    std::fs::create_dir(&last).expect("dir");
    let full = arm(
        &arms,
        &scratch,
        spec("f-ff", Kind::Download, None, &[&last], false),
        T0,
    );
    assert_eq!(full.expect_err("full").reason, "tooMany");
    let a = scratch.file("a.txt", "a");
    let staged = stage(
        spec("f-ab", Kind::Upload, Some("t1"), &[&a], true),
        Some(&scratch.uploads()),
    )
    .expect("staged");
    let generation = arms.generation();
    arms.clear(T0).finish();
    let late = arms.register(staged, generation, T0).finish().0;
    assert_eq!(late.expect_err("stopped").reason, "stopped");
    assert!(!std::path::Path::new(&join(&scratch.uploads(), "f-ab")).exists());
}

#[test]
fn a_download_path_names_one_file_unless_it_is_a_folder() {
    let scratch = Scratch::new();
    let target = scratch.path("out.zip");
    let refused = stage(spec("f-1", Kind::Download, None, &[&target], false), None);
    assert_eq!(refused.err().map(|r| r.reason), Some("onceForFile".into()));
    let existing = scratch.file("there.zip", "x");
    let refused = stage(spec("f-1", Kind::Download, None, &[&existing], true), None);
    assert_eq!(refused.err(), Some(Refusal::at("exists", &existing)));
}

#[test]
fn an_answered_upload_keeps_its_copies_until_its_tab_closes_even_eleven_minutes_later() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let report = scratch.file("report.pdf", "pdf");
    arm(
        &arms,
        &scratch,
        spec("f-a1b", Kind::Upload, Some("t1"), &[&report], true),
        T0,
    )
    .expect("armed");
    let picks = {
        let mut book = arms.book.lock();
        let mut purge = Vec::new();
        FileArms::upload_picks(&mut book, "f-a1b", &upload_ask(), T0 + 1.0, &mut purge)
    }
    .expect("answered");
    assert_eq!(std::fs::read_to_string(&picks[0]).expect("copy"), "pdf");
    let (_, counts) = arms.list(None, T0 + 2.0).finish();
    assert_eq!(
        counts.iter().map(|c| (c.0, c.1)).collect::<Vec<_>>(),
        vec![("cli_files_uploads_answered", 1)]
    );
    let shown = view(&arms, "f-a1b", T0 + 2.0);
    assert_eq!(shown["state"], "answered");
    assert_eq!(shown["chosen"], json!([report]));
    let empty = BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 0);
    arms.end_for_closed_tabs(&empty, T0 + 11.0 * 60.0).finish();
    assert!(
        !std::path::Path::new(&picks[0]).exists(),
        "closing the tab dropped the page's copy"
    );
}

#[test]
fn an_answered_upload_drops_its_copies_after_thirty_minutes() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let report = scratch.file("report.pdf", "pdf");
    arm(
        &arms,
        &scratch,
        spec("f-a2b", Kind::Upload, Some("t1"), &[&report], true),
        T0,
    )
    .expect("armed");
    let picks = {
        let mut book = arms.book.lock();
        FileArms::upload_picks(&mut book, "f-a2b", &upload_ask(), T0, &mut Vec::new())
    }
    .expect("answered");
    assert_eq!(arms.next_copy_deadline(), Some(T0 + 1800.0));
    arms.sweep(T0 + 1700.0).finish();
    assert!(std::path::Path::new(&picks[0]).exists());
    arms.sweep(T0 + 1801.0).finish();
    assert!(!std::path::Path::new(&picks[0]).exists());
}

#[test]
fn an_upload_with_two_files_fails_a_chooser_that_takes_one() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let a = scratch.file("a.txt", "a");
    let b = scratch.file("b.txt", "b");
    arm(
        &arms,
        &scratch,
        spec("f-a3b", Kind::Upload, Some("t1"), &[&a, &b], true),
        T0,
    )
    .expect("armed");
    let picks = {
        let mut book = arms.book.lock();
        FileArms::upload_picks(&mut book, "f-a3b", &upload_ask(), T0, &mut Vec::new())
    };
    assert_eq!(picks, None);
    let shown = view(&arms, "f-a3b", T0);
    assert_eq!(shown["state"], "failed");
    assert_eq!(shown["reason"], "oneFileOnly");
}

#[test]
fn a_tab_arm_takes_a_download_that_names_its_profile_by_folder() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let target = scratch.path("report.bin");
    let mut armed = spec("f-a1", Kind::Download, Some("t1"), &[&target], true);
    armed.engine_profile = Some(String::new());
    armed.profile_dir = Some("/profiles/Default".to_owned());
    arm(&arms, &scratch, armed, T0).expect("armed");
    let source = scratch.file("report.bin", "abc");
    let mut elsewhere = download("other", &source, "downloading", Some(T0 * 1000.0));
    elsewhere.profile = Some("/profiles/Profile 2".to_owned());
    assert!(
        !arms.note_download(&elsewhere, T0).finish().0.0,
        "another profile's download isn't taken"
    );
    let mut mine = download("d1", &source, "downloading", Some(T0 * 1000.0));
    mine.profile = Some("/profiles/Default".to_owned());
    let (claimed, _) = arms.note_download(&mine, T0).finish();
    assert_eq!(
        claimed,
        (true, None),
        "the engine names the profile by its folder"
    );
}

#[test]
fn a_once_download_arm_takes_the_next_new_download_and_places_it() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let target = scratch.path("invoice.zip");
    let mut armed = spec("f-d1", Kind::Download, None, &[&target], true);
    armed.before = HashSet::from(["old".to_owned()]);
    arm(&arms, &scratch, armed, T0).expect("armed");
    let first = scratch.file("a.zip", "12345");
    let ms = T0 * 1000.0;
    let (old, _) = arms
        .note_download(&download("old", &first, "finished", None), T0)
        .finish();
    assert_eq!(
        old,
        (false, None),
        "a download listed before the arm isn't taken"
    );
    let (early, _) = arms
        .note_download(
            &download("early", &first, "downloading", Some(ms - 1.0)),
            T0,
        )
        .finish();
    assert!(
        !early.0,
        "a download that started a millisecond before isn't taken"
    );
    let (claimed, _) = arms
        .note_download(&download("d9", &first, "downloading", Some(ms)), T0)
        .finish();
    assert_eq!(claimed, (true, None));
    let ((_, settle), _) = arms
        .note_download(&download("d9", &first, "finished", Some(ms)), T0 + 1.0)
        .finish();
    let settle = settle.expect("settles");
    let placed = arms.place(&settle);
    assert!(placed.ok, "{placed:?}");
    assert_eq!(placed.path, target);
    let (moved, counts) = arms.settled(&settle, &placed, T0 + 2.0).finish();
    assert_eq!(moved.as_deref(), Some(target.as_str()));
    assert!(counts.iter().any(|c| c.0 == "cli_files_downloads_placed"));
    assert_eq!(std::fs::read_to_string(&target).expect("placed"), "12345");
    let shown = view(&arms, "f-d1", T0 + 2.0);
    assert_eq!(shown["state"], "finished");
    assert_eq!(
        shown["downloads"],
        json!([{ "downloadId": "d9", "state": "finished", "path": target, "bytes": 5 }])
    );
    let second = scratch.file("b.zip", "x");
    let (next, _) = arms
        .note_download(
            &download("d10", &second, "downloading", Some(ms + 5.0)),
            T0 + 3.0,
        )
        .finish();
    assert!(!next.0, "a once arm takes one download");
}

#[test]
fn a_cancelled_or_private_download_places_nothing() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let target = scratch.path("gone.zip");
    arm(
        &arms,
        &scratch,
        spec("f-d2", Kind::Download, None, &[&target], true),
        T0,
    )
    .expect("armed");
    let source = scratch.file("gone-src.zip", "x");
    let mut private = download("p1", &source, "downloading", None);
    private.off_the_record = Some(true);
    assert_eq!(arms.note_download(&private, T0).finish().0, (false, None));
    let failed_elsewhere = download("f1", &source, "failed", None);
    assert!(
        !arms.note_download(&failed_elsewhere, T0).finish().0.0,
        "a failed download outside a staging folder never claims an arm"
    );
    arms.note_download(&download("c1", &source, "downloading", None), T0)
        .finish();
    let ((claimed, settle), counts) = arms
        .note_download(&download("c1", &source, "cancelled", None), T0 + 1.0)
        .finish();
    assert!(claimed && settle.is_none());
    assert!(counts.iter().any(|c| c.0 == "cli_files_arm_failures"));
    let shown = view(&arms, "f-d2", T0 + 1.0);
    assert_eq!(shown["state"], "cancelled");
    assert!(std::path::Path::new(&source).exists());
    assert!(!std::path::Path::new(&target).exists());
}

#[test]
fn a_move_that_would_replace_a_file_fails_and_says_so() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let target = scratch.path("x.zip");
    arm(
        &arms,
        &scratch,
        spec("f-d3", Kind::Download, None, &[&target], true),
        T0,
    )
    .expect("armed");
    let source = scratch.file("x-src.zip", "x");
    arms.note_download(&download("d1", &source, "downloading", None), T0)
        .finish();
    let ((_, settle), _) = arms
        .note_download(&download("d1", &source, "finished", None), T0)
        .finish();
    std::fs::write(&target, "someone else's").expect("write");
    let settle = settle.expect("settle");
    let placed = arms.place(&settle);
    assert_eq!(placed.reason.as_deref(), Some("exists"));
    arms.settled(&settle, &placed, T0).finish();
    let shown = view(&arms, "f-d3", T0);
    assert_eq!(shown["state"], "failed");
    assert_eq!(shown["downloads"][0]["reason"], "exists");
    assert_eq!(
        std::fs::read_to_string(&target).expect("kept"),
        "someone else's"
    );
}

#[test]
fn a_folder_arm_keeps_each_downloads_name_and_numbers_clashes() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let folder = scratch.path("Inbox");
    std::fs::create_dir(&folder).expect("dir");
    arm(
        &arms,
        &scratch,
        spec("f-d4", Kind::Download, None, &[&folder], false),
        T0,
    )
    .expect("armed");
    for (n, id) in ["one", "two"].iter().enumerate() {
        let sub = scratch.path(&format!("src{n}"));
        std::fs::create_dir(&sub).expect("dir");
        let source = join(&sub, "a.zip");
        std::fs::write(&source, *id).expect("write");
        arms.note_download(&download(id, &source, "downloading", None), T0)
            .finish();
        let ((_, settle), _) = arms
            .note_download(&download(id, &source, "finished", None), T0)
            .finish();
        let settle = settle.expect("settle");
        let placed = arms.place(&settle);
        assert!(placed.ok, "{placed:?}");
        arms.settled(&settle, &placed, T0).finish();
    }
    assert_eq!(
        std::fs::read_to_string(join(&folder, "a.zip")).expect("first"),
        "one"
    );
    assert_eq!(
        std::fs::read_to_string(join(&folder, "a (1).zip")).expect("second"),
        "two"
    );
}

#[test]
fn a_staged_download_arriving_thirteen_minutes_after_its_panel_is_still_claimed_and_placed() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let target = scratch.path("slow.zip");
    arm(
        &arms,
        &scratch,
        spec("f-d5", Kind::Download, None, &[&target], true),
        T0,
    )
    .expect("armed");
    let ask = PanelAsk {
        save: true,
        ..upload_ask()
    };
    let staged = {
        let mut book = arms.book.lock();
        FileArms::download_picks(&mut book, "f-d5", &ask, None, T0 + 1.0)
    }
    .expect("staged")
    .remove(0);
    assert!(
        staged.starts_with(&scratch.path(".ardia-arm-f-d5-")),
        "{staged}"
    );
    assert!(staged.ends_with("/slow.zip"));
    std::fs::write(&staged, "late").expect("write");
    let later = T0 + 13.0 * 60.0;
    arms.list(None, later).finish();
    let start = Some(T0 * 1000.0 + 500.0);
    let (claimed, _) = arms
        .note_download(&download("late", &staged, "downloading", start), later)
        .finish();
    assert!(claimed.0, "the staged download is claimed");
    let ((_, settle), _) = arms
        .note_download(&download("late", &staged, "finished", start), later)
        .finish();
    let settle = settle.expect("settle");
    let placed = arms.place(&settle);
    assert!(placed.ok, "{placed:?}");
    assert_eq!(std::fs::read_to_string(&target).expect("placed"), "late");
    assert!(
        !std::path::Path::new(&parent_of(&staged)).exists(),
        "the staging folder is removed"
    );
}

#[test]
fn an_automatic_download_that_claimed_the_arm_leaves_nothing_for_a_later_save_panel() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let target = scratch.path("out.zip");
    arm(
        &arms,
        &scratch,
        spec("f-d6", Kind::Download, None, &[&target], true),
        T0,
    )
    .expect("armed");
    let source = scratch.file("auto.zip", "x");
    arms.note_download(&download("auto", &source, "downloading", None), T0)
        .finish();
    let ask = PanelAsk {
        save: true,
        ..upload_ask()
    };
    let staged = {
        let mut book = arms.book.lock();
        FileArms::download_picks(&mut book, "f-d6", &ask, None, T0)
    };
    assert_eq!(staged, None);
}

#[test]
fn a_prompted_download_waits_for_its_own_profile_and_start_time() {
    let arms = FileArms::default();
    let mut waiting = download("w1", "", "downloading", Some(T0 * 1000.0 + 10.0));
    waiting.profile = Some("Work".into());
    arms.note_prompt(&waiting, T0);
    let mut book = arms.book.lock();
    assert!(book.awaiting(T0 + 1.0, "Work"));
    assert!(!book.awaiting(T0 + 1.0, ""));
    assert!(
        !book.awaiting(T0 + 21.0, "Work"),
        "a picker shows within 20 seconds"
    );
    assert!(!book.take_target(T0 + 1.0, "Work", T0 * 1000.0 + 11.0));
    assert!(book.take_target(T0 + 1.0, "Work", T0 * 1000.0));
    assert!(
        !book.take_target(T0 + 1.0, "Work", T0 * 1000.0),
        "each prompt is taken once"
    );
}

#[test]
fn disarm_clears_only_the_named_waiting_arms() {
    let scratch = Scratch::new();
    let arms = FileArms::default();
    let a = scratch.path("a");
    let b = scratch.path("b");
    std::fs::create_dir(&a).expect("dir");
    std::fs::create_dir(&b).expect("dir");
    arm(
        &arms,
        &scratch,
        spec("f-1a", Kind::Download, None, &[&a], false),
        T0,
    )
    .expect("armed");
    arm(
        &arms,
        &scratch,
        spec("f-1b", Kind::Download, None, &[&b], false),
        T0,
    )
    .expect("armed");
    let only = ["f-1a".to_owned()];
    assert_eq!(arms.disarm(Some(&only), T0).finish().0, 1);
    assert_eq!(arms.disarm(Some(&only), T0).finish().0, 0);
    assert_eq!(view(&arms, "f-1a", T0)["state"], "cleared");
    assert_eq!(view(&arms, "f-1b", T0)["state"], "armed");
    assert_eq!(arms.disarm(None, T0).finish().0, 1);
    let rows = arms.list(None, T0 + 601.0).finish().0;
    assert!(
        rows.is_empty(),
        "ended arms leave the list after ten minutes"
    );
}
