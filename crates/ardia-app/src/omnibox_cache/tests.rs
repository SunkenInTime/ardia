use std::path::Path;
use std::time::{Duration, Instant};

use ardia_state::ids::{IdGen, WindowId};
use ardia_state::omnibox::local_store::DATABASE_FILE;
use ardia_state::persistence::session::SessionData;
use ardia_state::store::ReplaceLibraryOutcome;
use ardia_state::{Action, BrowserStore, ProfileId};

use super::*;

const NOW: i64 = 1_798_000_000_000;
const MAIL: &str = "https://mail.example/";
const NEWS: &str = "https://news.example/";

struct Launch {
    store: Arc<BrowserStore>,
    caches: Caches<Box<dyn Fn(String, History)>>,
    profile: ProfileId,
}

fn fresh_store() -> Arc<BrowserStore> {
    let state = BrowserState::from_session(SessionData::fresh(Default::default()), NOW);
    Arc::new(BrowserStore::in_memory(state, IdGen::with_launch("cache")))
}

impl Launch {
    fn new(chromium: &Path) -> Self {
        let store = fresh_store();
        let recalls = Arc::clone(&store);
        let recall: Box<dyn Fn(String, History)> = Box::new(move |engine, last_launch| {
            recalls.commit_histories(|map| map.recall(&engine, last_launch));
        });
        let profile = store.snapshot().profile_order[0].clone();
        let mut launch = Launch {
            store,
            caches: Caches {
                chromium_dir: chromium.to_owned(),
                recall,
                open: BTreeMap::new(),
            },
            profile,
        };
        launch.follow();
        launch
    }

    fn follow(&mut self) {
        for _ in 0..2 {
            self.caches.follow(&self.store.snapshot());
        }
    }

    fn take(&mut self, action: Action) {
        self.store.dispatch_at(action, NOW).unwrap();
        self.follow();
    }

    fn visit(&mut self, url: &str) {
        let profile = self.profile.clone();
        self.take(visit(profile, url));
    }

    fn engine_answers(&mut self, pages: &[&str]) {
        let mut history = History::default();
        for url in pages {
            history.record_visit(url, "", None, NOW);
        }
        let state = self.store.snapshot();
        let answered = self.store.replace_history_if_current(
            &self.profile,
            &state.engine_profile(&self.profile),
            state.history_of(&self.profile),
            Arc::new(history),
        );
        assert_eq!(answered, ReplaceLibraryOutcome::Applied);
        self.follow();
    }

    fn suggested_in(&self, profile: &ProfileId) -> Vec<String> {
        let state = self.store.snapshot();
        let history = state.suggestion_history(profile);
        let entries = history.into_iter().flat_map(|history| history.entries());
        let mut urls: Vec<_> = entries.map(|entry| entry.url.clone()).collect();
        urls.sort();
        urls
    }

    fn suggested(&self) -> Vec<String> {
        self.suggested_in(&self.profile)
    }
}

fn visit(profile: ProfileId, url: &str) -> Action {
    Action::RecordVisit {
        profile,
        url: url.to_owned(),
        title: String::new(),
        favicon: None,
    }
}

fn chromium() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("Default")).unwrap();
    folder
}

fn on_disk(chromium: &Path, text: &str) -> bool {
    ["", "-wal"].into_iter().any(|suffix| {
        let file = chromium
            .join("Default")
            .join(format!("{DATABASE_FILE}{suffix}"));
        let bytes = std::fs::read(file).unwrap_or_default();
        bytes
            .windows(text.len())
            .any(|part| part == text.as_bytes())
    })
}

#[test]
fn a_visit_is_suggested_at_the_next_launch_before_the_engine_answers() {
    let folder = chromium();
    let mut first = Launch::new(folder.path());
    first.engine_answers(&[MAIL]);
    first.visit(NEWS);
    assert_eq!(first.suggested(), [MAIL, NEWS]);
    drop(first);

    let mut next = Launch::new(folder.path());
    assert_eq!(next.suggested(), [MAIL, NEWS]);
    assert!(next.store.snapshot().history_of(&next.profile).is_none());
    next.visit(MAIL);
    let state = next.store.snapshot();
    let shown = state.suggestion_history(&next.profile).unwrap();
    assert_eq!(shown.get(MAIL).unwrap().visits, 2);
    assert_eq!(state.history_of(&next.profile).unwrap().len(), 1);
    drop(state);

    next.engine_answers(&[MAIL]);
    assert_eq!(next.suggested(), [MAIL]);
    drop(next);
    assert!(!on_disk(folder.path(), "news.example"));
    assert_eq!(Launch::new(folder.path()).suggested(), [MAIL]);
}

#[test]
fn every_way_to_delete_a_page_reaches_the_disk_and_the_next_launch() {
    let profile = fresh_store().snapshot().profile_order[0].clone();
    let deletes = [
        Action::RemoveHistory {
            profile: profile.clone(),
            url: NEWS.to_owned(),
        },
        Action::RemoveHistoryPages {
            profile: profile.clone(),
            urls: vec![NEWS.to_owned()],
        },
        Action::DropHistoryPages {
            profile: profile.clone(),
            urls: vec![NEWS.to_owned()],
        },
        Action::ClearHistory {
            profile,
            since: None,
            until: NOW,
        },
    ];
    for delete in deletes {
        for engine_answered in [false, true] {
            let case = format!("{delete:?}, engine answered: {engine_answered}");
            let folder = chromium();
            let mut first = Launch::new(folder.path());
            first.engine_answers(&[MAIL, NEWS]);
            drop(first);
            assert!(on_disk(folder.path(), "news.example"), "{case}");

            let mut launch = Launch::new(folder.path());
            if engine_answered {
                launch.engine_answers(&[MAIL, NEWS]);
            }
            launch.take(delete.clone());
            let clears = matches!(delete, Action::ClearHistory { .. });
            let left: &[&str] = if clears { &[] } else { &[MAIL] };
            assert_eq!(launch.suggested(), left, "{case}");
            assert!(!on_disk(folder.path(), "news.example"), "{case}");
            drop(launch);
            assert_eq!(Launch::new(folder.path()).suggested(), left, "{case}");
        }
    }
}

#[test]
fn a_wipe_inside_chromium_empties_the_file_even_if_the_app_still_has_the_pages() {
    let folder = chromium();
    let mut first = Launch::new(folder.path());
    first.engine_answers(&[MAIL, NEWS]);
    first.store.commit_histories(|map| map.wiped(String::new()));
    first.follow();
    assert!(!on_disk(folder.path(), ".example"));
    first.engine_answers(&[MAIL, NEWS]);
    first.visit("https://later.example/");
    assert!(!on_disk(folder.path(), "news.example"));
    drop(first);
    assert_eq!(
        Launch::new(folder.path()).suggested(),
        ["https://later.example/"]
    );
}

#[test]
fn a_visit_before_the_engine_ever_answered_is_saved() {
    let folder = chromium();
    let mut first = Launch::new(folder.path());
    first.visit(MAIL);
    drop(first);
    assert_eq!(Launch::new(folder.path()).suggested(), [MAIL]);
}

#[test]
fn a_private_window_reads_the_saved_pages_and_adds_none() {
    let folder = chromium();
    let mut first = Launch::new(folder.path());
    first.engine_answers(&[MAIL]);
    drop(first);

    let mut launch = Launch::new(folder.path());
    let private = ProfileId::incognito(&WindowId::new("w-private"), &launch.profile);
    launch.take(visit(private.clone(), "https://secret.example/"));
    assert_eq!(launch.suggested_in(&private), [MAIL]);
    assert_eq!(launch.suggested(), [MAIL]);
    launch.visit(NEWS);
    assert!(on_disk(folder.path(), "news.example"));
    assert!(!on_disk(folder.path(), "secret.example"));
    assert_eq!(launch.caches.open.len(), 1);
}

#[test]
fn a_removed_profiles_file_is_let_go() {
    let folder = chromium();
    let mut launch = Launch::new(folder.path());
    launch.engine_answers(&[MAIL]);
    let profile_dir = folder.path().join("Default");
    assert!(LocalStore::open(&profile_dir).is_err());
    launch.caches.follow(&BrowserState::default());
    let left = LocalStore::open(&profile_dir).unwrap();
    assert_eq!(left.query_instant("", 0, 9).len(), 1);
}

#[test]
fn the_quit_waits_until_the_last_visit_is_saved() {
    let folder = chromium();
    let engine: Arc<dyn ardia_engine::BrowserEngine> =
        Arc::new(ardia_engine::MockBrowserEngine::started());
    let app = AppCoordinator::new(fresh_store(), engine, crate::CoordinatorConfig::default());
    app.start_omnibox_cache(folder.path().to_owned());
    let profile = app.store().snapshot().profile_order[0].clone();
    let limit = Instant::now() + Duration::from_secs(60);
    while app.store().snapshot().history.settled("").is_none() {
        assert!(Instant::now() < limit, "the saved pages were never read");
        app.pump();
        std::thread::yield_now();
    }
    app.store().dispatch(visit(profile, MAIL)).unwrap();
    assert!(app.stop_extras_by(limit));
    let saved = LocalStore::open(&folder.path().join("Default")).unwrap();
    assert_eq!(saved.query_instant("", 0, 9).len(), 1);
}
