use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ardia_engine::mock::MockCall;
use ardia_engine::{EngineEvent, MediaAccess, PipKind, PipState};
use ardia_state::live::{CompletionState, LiveFolderKind, LiveSourceId};
use ardia_state::model::{LiveItem as TabLiveItem, Orientation};
use ardia_state::tab_use::TabUse;
use ardia_state::windows::WindowKind;
use ardia_state::{Action, BrowserStore, NewTab, PageUpdate, TabId, WindowId};

use crate::live::{Endpoints, LiveHub, MainWork, SecretStore, sources};
use crate::tab_lifecycle::tests::World;

mod unsaved_work;

const ITEM: &str = "bitbucket:1";

struct MergedPullRequest {
    hub: Arc<LiveHub>,
    store: Arc<BrowserStore>,
    window: WindowId,
    start: TabId,
    folder: String,
    item: &'static str,
    tab: TabId,
}

impl MergedPullRequest {
    fn new() -> Self {
        let store = Arc::new(crate::test_fixtures::fresh_store(
            ardia_state::ids::IdGen::with_launch("waiting"),
        ));
        let window = store
            .dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: Some("https://start.example/".into()),
                frame: None,
            })
            .expect("open a window")
            .window
            .expect("a window");
        Self::in_window(store, window, ITEM)
    }

    fn on_github() -> Self {
        let plain = Self::new();
        Self::in_window(plain.store, plain.window, "github:1")
    }

    fn in_a_running_app() -> (World, Self) {
        let world = World::new(0);
        let store = Arc::clone(world.app.store());
        let window = store.snapshot().tabs[&world.front].window_id.clone();
        let pr = Self::in_window(store, window, ITEM);
        let (app, hub) = (Arc::downgrade(&world.app), Arc::downgrade(&pr.hub));
        pr.hub.set_main_runner(Arc::new(move |work: MainWork| {
            if let (Some(app), Some(hub)) = (app.upgrade(), hub.upgrade()) {
                app.post(move |_| work(&hub));
            }
        }));
        world.pump();
        (world, pr)
    }

    fn in_window(store: Arc<BrowserStore>, window: WindowId, item: &'static str) -> Self {
        let hub = LiveHub::new(
            None,
            SecretStore::isolated(std::env::temp_dir()),
            None,
            Endpoints { mock: None },
            Some(Arc::clone(&store)),
        );
        hub.watch_waiting_tabs();
        let state = store.snapshot();
        let start = state
            .active_tab(window.as_str())
            .expect("a start tab")
            .id
            .clone();
        let profile = state.windows[&window].profile_id.as_str().to_owned();
        let folder = hub.update(false, |live| {
            let id = live.create_folder(
                "lf-waiting".into(),
                &profile,
                LiveFolderKind::PullRequests,
                Some(vec![LiveSourceId::Bitbucket]),
                0,
            );
            live.update_folder(&id, |folder| folder.show_completed = false);
            id
        });
        let mut this = Self {
            hub,
            store,
            window,
            start,
            folder,
            item,
            tab: TabId::new(""),
        };
        this.tab = this.open_tab("https://bitbucket.org/a/b/pull-requests/1");
        this.own(&this.tab);
        this
    }

    fn act(&self, action: Action) -> ardia_state::Outcome {
        self.store.dispatch(action).expect("the action applies")
    }

    fn open_tab(&self, url: &str) -> TabId {
        self.act(Action::NewTab {
            window: self.window.clone(),
            tab: NewTab {
                url: Some(url.into()),
                background: true,
                ..NewTab::default()
            },
        })
        .tab
        .expect("a tab")
    }

    fn own(&self, tab: &TabId) {
        self.act(Action::SetTabLiveItem {
            tab: tab.clone(),
            live_item: Some(TabLiveItem {
                folder_id: self.folder.clone(),
                item_id: self.item.into(),
                completed: false,
            }),
            home: None,
        });
    }

    fn activate(&self, tab: &TabId) {
        self.act(Action::ActivateTab { tab: tab.clone() });
    }

    fn update(&self, update: PageUpdate) {
        self.act(Action::UpdatePage {
            tab: self.tab.clone(),
            update,
        });
    }

    fn uses(&self, in_use: TabUse) {
        self.update(PageUpdate {
            in_use: Some(in_use),
            ..PageUpdate::default()
        });
    }

    fn merge(&self) {
        self.hub.mark_completed_tabs_for(
            &self.folder,
            &HashMap::from([(self.item.to_owned(), CompletionState::Merged)]),
            &HashSet::new(),
            None,
        );
    }

    fn sign_in(&self, login: Option<&str>) {
        let generation = self.hub.github_generation.load(Ordering::Acquire) + 1;
        self.hub.set_account_state(
            LiveSourceId::Github,
            login.map(|login| sources::account(login, None, None, 1)),
            Some(generation),
        );
    }

    fn refresh_finds_nothing_new(&self) {
        self.hub
            .mark_completed_tabs_for(&self.folder, &HashMap::new(), &HashSet::new(), None);
    }

    fn is_open(&self) -> bool {
        self.store.snapshot().tab(self.tab.as_str()).is_some()
    }

    fn stays_open_while(&self, in_use: TabUse) {
        self.uses(in_use);
        self.merge();
        assert!(self.is_open(), "{in_use:?} keeps the tab open");
        self.uses(TabUse::NONE);
        assert!(!self.is_open(), "the tab closes once {in_use:?} ends");
    }
}

#[test]
fn a_merged_pull_requests_tab_nobody_uses_closes() {
    let pr = MergedPullRequest::new();
    pr.merge();
    assert!(!pr.is_open());
    assert!(pr.hub.waiting.tabs.lock().is_empty());
}

#[test]
fn a_merged_pull_requests_tab_you_look_at_closes_when_you_switch_away() {
    let pr = MergedPullRequest::new();
    pr.activate(&pr.tab);
    pr.merge();
    assert!(pr.is_open());
    pr.activate(&pr.start);
    assert!(!pr.is_open());
}

#[test]
fn a_merged_pull_requests_tab_beside_the_active_pane_waits_for_the_split_to_leave_the_screen() {
    let pr = MergedPullRequest::new();
    let beside = pr.open_tab("https://beside.example/");
    pr.act(Action::SplitTabs {
        tabs: vec![beside.clone(), pr.tab.clone()],
        orientation: Orientation::Horizontal,
    });
    pr.activate(&beside);
    pr.merge();
    assert!(pr.is_open(), "the pane is on screen");
    pr.activate(&pr.start);
    assert!(!pr.is_open());
}

#[test]
fn a_merged_pull_requests_tab_closes_when_its_split_on_screen_is_separated() {
    let pr = MergedPullRequest::new();
    let beside = pr.open_tab("https://beside.example/");
    pr.act(Action::SplitTabs {
        tabs: vec![beside.clone(), pr.tab.clone()],
        orientation: Orientation::Horizontal,
    });
    pr.activate(&beside);
    pr.merge();
    assert!(pr.is_open());
    pr.act(Action::RemoveFromSplit {
        tab: pr.tab.clone(),
    });
    if pr.is_open() {
        pr.activate(&pr.start);
    }
    assert!(!pr.is_open());
}

#[test]
fn a_merged_pull_requests_tab_shown_in_a_peek_waits_for_the_peek_to_close() {
    let mut pr = MergedPullRequest::new();
    let page = pr
        .act(Action::OpenPeek {
            window: pr.window.clone(),
            url: "https://bitbucket.org/a/b/pull-requests/1".into(),
            source: Some(pr.start.clone()),
        })
        .tab
        .or_else(|| {
            pr.store
                .snapshot()
                .shown_peek(pr.window.as_str())
                .map(|peek| peek.tab_id.clone())
        })
        .expect("a peek");
    pr.own(&page);
    pr.tab = page;
    pr.merge();
    assert!(pr.is_open(), "the peek is on screen");
    assert!(pr.store.snapshot().shown_peek(pr.window.as_str()).is_some());
    pr.act(Action::ClosePeek {
        window: pr.window.clone(),
    });
    assert!(!pr.is_open());
}

#[test]
fn a_merged_pull_requests_tab_shown_in_another_window_waits_for_that_window() {
    let pr = MergedPullRequest::new();
    let other = pr
        .act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: Some("https://other.example/".into()),
            frame: None,
        })
        .window
        .expect("another window");
    let there = pr
        .store
        .snapshot()
        .active_tab(other.as_str())
        .expect("its tab")
        .id
        .clone();
    pr.act(Action::MoveTab {
        tab: pr.tab.clone(),
        window: other,
        index: 0,
    });
    pr.activate(&pr.tab);
    pr.act(Action::FocusWindow {
        window: pr.window.clone(),
    });
    pr.merge();
    assert!(pr.is_open(), "the unfocused window still shows it");
    pr.activate(&there);
    assert!(!pr.is_open());
}

#[test]
fn a_merged_pull_requests_tab_with_a_picture_in_picture_video_waits_for_it_to_close() {
    MergedPullRequest::new().stays_open_while(TabUse::PICTURE_IN_PICTURE);
}

#[test]
fn a_merged_pull_requests_tab_playing_through_a_silent_passage_waits_for_the_pause() {
    let pr = MergedPullRequest::new();
    let audible = |on| PageUpdate {
        audible: Some(on),
        ..PageUpdate::default()
    };
    pr.uses(TabUse::PLAYING);
    pr.update(audible(true));
    pr.merge();
    assert!(pr.is_open());
    pr.update(audible(false));
    assert!(pr.is_open(), "silence isn't the end of playback");
    pr.uses(TabUse::NONE);
    assert!(!pr.is_open());
}

#[test]
fn a_merged_pull_requests_tab_playing_sound_closes_when_the_sound_stops() {
    let pr = MergedPullRequest::new();
    let audible = |on| PageUpdate {
        audible: Some(on),
        ..PageUpdate::default()
    };
    pr.update(audible(true));
    pr.merge();
    assert!(pr.is_open());
    pr.update(audible(false));
    assert!(!pr.is_open());
}

#[test]
fn a_merged_pull_requests_tab_in_a_tab_share_waits_for_the_share_to_end() {
    MergedPullRequest::new().stays_open_while(TabUse::SHARING);
}

#[test]
fn a_merged_pull_requests_tab_using_the_camera_microphone_or_screen_waits_for_it_to_stop() {
    MergedPullRequest::new().stays_open_while(TabUse::CAPTURING);
}

#[test]
fn a_waiting_tab_stays_when_show_completed_turns_on_before_you_leave_it() {
    let pr = MergedPullRequest::new();
    pr.activate(&pr.tab);
    pr.merge();
    pr.hub.update(false, |live| {
        live.update_folder(&pr.folder, |folder| folder.show_completed = true);
    });
    pr.activate(&pr.start);
    assert!(pr.is_open());
    assert!(pr.hub.waiting.tabs.lock().is_empty());
}

#[test]
fn a_merged_pull_requests_tab_moved_into_a_pinned_group_is_the_users_now() {
    let pr = MergedPullRequest::new();
    pr.act(Action::GroupTabs {
        tabs: vec![pr.tab.clone()],
        name: "Mine".into(),
        pinned: true,
    });
    pr.merge();
    assert!(pr.is_open());
    assert!(pr.hub.waiting.tabs.lock().is_empty());
}

#[test]
fn a_tab_marked_for_one_github_account_stays_after_you_sign_in_to_another() {
    let pr = MergedPullRequest::on_github();
    pr.sign_in(Some("first"));
    pr.activate(&pr.tab);
    pr.merge();
    pr.sign_in(None);
    pr.sign_in(Some("second"));
    pr.activate(&pr.start);
    assert!(pr.is_open(), "leaving the tab closed it");
    pr.refresh_finds_nothing_new();
    assert!(pr.is_open(), "the second account's refresh closed it");
    pr.merge();
    assert!(
        !pr.is_open(),
        "it closes once the second account finds it merged"
    );
}

#[test]
fn a_tab_marked_before_you_sign_in_to_github_again_still_closes() {
    let pr = MergedPullRequest::on_github();
    pr.sign_in(Some("first"));
    pr.activate(&pr.tab);
    pr.merge();
    pr.sign_in(None);
    pr.sign_in(Some("first"));
    assert!(pr.is_open());
    pr.activate(&pr.start);
    assert!(!pr.is_open());
}

#[test]
fn a_close_that_runs_before_the_old_accounts_marks_are_forgotten_leaves_the_tab() {
    let pr = MergedPullRequest::on_github();
    pr.sign_in(Some("first"));
    pr.activate(&pr.tab);
    pr.merge();
    let jobs: Arc<parking_lot::Mutex<Vec<MainWork>>> = Arc::default();
    let queue = Arc::clone(&jobs);
    pr.hub
        .set_main_runner(Arc::new(move |work| queue.lock().push(work)));
    pr.sign_in(Some("second"));
    pr.activate(&pr.start);
    let waiting = std::mem::take(&mut *jobs.lock());
    assert_eq!(waiting.len(), 2);
    for job in waiting.into_iter().rev() {
        job(&pr.hub);
        assert!(pr.is_open());
    }
    pr.refresh_finds_nothing_new();
    assert!(pr.is_open());
}

fn report_pip(world: &World, pr: &MergedPullRequest, active: bool, kind: PipKind) {
    world.engine.emit(EngineEvent::PipChanged {
        tab: world.engine_tab(&pr.tab),
        state: PipState {
            active,
            kind,
            ..PipState::default()
        },
    });
    world.pump();
}

fn after_an_ignored_exit(kind: PipKind) -> (World, MergedPullRequest) {
    let (world, pr) = MergedPullRequest::in_a_running_app();
    report_pip(&world, &pr, true, kind);
    pr.merge();
    world.app.toggle_pip_for(pr.tab.clone());
    world.pump();
    assert!(pr.is_open(), "the {kind:?} may still be open");
    assert!(!world.app.media_pip_open_for(&pr.tab));
    (world, pr)
}

#[test]
fn a_picture_in_picture_video_that_ignores_the_exit_keeps_its_tab_until_it_closes() {
    let _scope = crate::control_scope::ControlScope::isolated();
    for kind in [PipKind::Video, PipKind::Document] {
        let (world, pr) = after_an_ignored_exit(kind);
        report_pip(&world, &pr, false, kind);
        assert!(!pr.is_open(), "nothing uses the tab any more");
    }
}

#[test]
fn the_next_click_after_an_ignored_exit_opens_picture_in_picture_again() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let (world, pr) = after_an_ignored_exit(PipKind::Video);
    let page = world.engine_tab(&pr.tab);
    world.engine.take_calls();
    world.app.toggle_pip_for(pr.tab.clone());
    world.pump();
    assert!(
        world
            .engine
            .take_calls()
            .contains(&MockCall::EnterPip(page))
    );
    assert!(world.app.media_pip_open_for(&pr.tab));
    assert!(pr.is_open());
    report_pip(&world, &pr, false, PipKind::Video);
    assert!(!pr.is_open());
}

#[test]
fn a_tab_whose_exit_report_never_comes_closes_once_its_page_changes_or_goes() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let (world, pr) = after_an_ignored_exit(PipKind::Video);
    world
        .engine
        .simulate_page_message(world.engine_tab(&pr.tab), "hello", "{}", "", true)
        .unwrap();
    world.pump();
    assert!(!pr.is_open(), "it shows another page");

    let (world, pr) = after_an_ignored_exit(PipKind::Video);
    world.app.clear_page_media(&pr.tab);
    world.pump();
    assert!(!pr.is_open(), "its page is gone");
}

#[test]
fn a_capture_reported_right_after_you_leave_the_tab_keeps_it_until_the_capture_ends() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let (world, pr) = MergedPullRequest::in_a_running_app();
    let report = |camera| {
        world.engine.emit(EngineEvent::MediaAccessChanged {
            tab: world.engine_tab(&pr.tab),
            access: MediaAccess {
                camera,
                ..MediaAccess::default()
            },
        });
    };
    pr.activate(&pr.tab);
    world.pump();
    pr.merge();
    pr.activate(&pr.start);
    report(true);
    world.pump();
    assert!(pr.is_open(), "the camera is on");
    report(false);
    world.pump();
    assert!(!pr.is_open());
}
