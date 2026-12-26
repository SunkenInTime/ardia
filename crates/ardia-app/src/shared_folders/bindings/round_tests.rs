use super::*;
use ardia_state::ids::IdGen;

pub(crate) fn mac(launch: &str) -> (Arc<BrowserStore>, ardia_state::WindowId) {
    let store = Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
        launch,
    )));
    let window = store
        .dispatch(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(ProfileId::new("default")),
            url: Some("https://home.example/".into()),
            frame: None,
        })
        .unwrap()
        .window
        .unwrap();
    (store, window)
}

pub(crate) fn shared_group(
    store: &BrowserStore,
    window: &ardia_state::WindowId,
    links: &[(&str, &str)],
) -> GroupId {
    let s = store.snapshot();
    let (mut next, group) = with_shared_group(&s, window, "Team Links", store.ids(), 1).unwrap();
    for (title, url) in links {
        let id = ardia_state::TabId::from(store.ids().next("t"));
        let mut tab = ardia_state::tabs::Tab::new(
            id.clone(),
            window.clone(),
            ProfileId::new("default"),
            *url,
            1,
        );
        tab.title = (*title).to_owned();
        tab.pinned_url = Some((*url).to_owned());
        Arc::make_mut(&mut next.tabs).insert(id.clone(), Arc::new(tab));
        let groups = Arc::make_mut(&mut next.groups);
        let g = Arc::make_mut(groups.get_mut(&group).unwrap());
        g.tab_ids.push(id.clone());
        let w = Arc::make_mut(Arc::make_mut(&mut next.windows).get_mut(window).unwrap());
        w.tab_ids.push(id);
    }
    store.replace(next);
    group
}

fn links_in(store: &BrowserStore, group: &GroupId) -> Vec<(String, String)> {
    let s = store.snapshot();
    s.groups[group]
        .tab_ids
        .iter()
        .filter_map(|id| s.tabs.get(id))
        .filter(|t| sf::is_shareable_url(t.pin_home()))
        .map(|t| {
            (
                t.custom_title.clone().unwrap_or_else(|| t.title.clone()),
                t.pin_home().to_owned(),
            )
        })
        .collect()
}

#[test]
fn a_share_whose_bind_fails_to_save_reports_not_saved() {
    let data = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let (store, window) = mac("w");
    let group = shared_group(&store, &window, &[]);
    let folders = SharedFolders::new(data.path(), true, store.clone(), Weak::new());
    let made = create(&shared.path().to_string_lossy(), None, "Team Links").unwrap();
    let profile = ProfileId::new("default");
    let key = store.snapshot().groups[&group].pin_key().to_owned();
    std::fs::create_dir_all(data.path().join(DOC).join("in-the-way")).unwrap();
    assert_eq!(
        folders.bind_if_unbound(&profile, &key, &made),
        Binding::NotSaved,
        "Share Folder reported a binding that was never saved"
    );
}

const ONE_KEPT: &str =
    r#"{"folders":{"default":{"kept":{"path":"/kept","base":[],"addedAt":1}}},"version":1}"#;

fn bind_another(data: &Path) -> bool {
    let (store, _) = mac("w");
    let folders = SharedFolders::new(data, true, store, Weak::new());
    folders.bind(&ProfileId::new("default"), "added", "/added", None)
}

fn keys_saved(data: &Path) -> Vec<String> {
    let mut keys: Vec<String> = load_folders(data)
        .unwrap()
        .into_keys()
        .map(|(_, key)| key)
        .collect();
    keys.sort();
    keys
}

#[test]
fn a_damaged_or_newer_file_survives_a_bind() {
    let damaged = &ONE_KEPT[..ONE_KEPT.len() - 20];
    let newer = ONE_KEPT.replace(r#""version":1"#, r#""version":2"#);
    for on_disk in [damaged, "", "[1, 2, 3]", newer.as_str()] {
        let data = tempfile::tempdir().unwrap();
        let doc = data.path().join(DOC);
        std::fs::write(&doc, on_disk).unwrap();
        assert!(load_folders(data.path()).is_err(), "{on_disk}");
        assert!(!bind_another(data.path()), "{on_disk}: it says it saved");
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), on_disk);
    }
}

#[test]
fn a_file_that_cant_be_read_survives_a_bind() {
    use std::os::unix::fs::PermissionsExt;
    let data = tempfile::tempdir().unwrap();
    let doc = data.path().join(DOC);
    std::fs::write(&doc, ONE_KEPT).unwrap();
    std::fs::set_permissions(&doc, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable_anyway = std::fs::read(&doc).is_ok();
    assert_eq!(bind_another(data.path()), readable_anyway);
    std::fs::set_permissions(&doc, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(keys_saved(data.path()).contains(&"kept".to_owned()));
}

#[test]
fn a_damaged_file_comes_back_from_its_last_good_copy_and_a_bind_adds_to_it() {
    let data = tempfile::tempdir().unwrap();
    let doc = data.path().join(DOC);
    std::fs::write(&doc, ONE_KEPT).unwrap();
    assert!(bind_another(data.path()));
    assert_eq!(keys_saved(data.path()), ["added", "kept"]);
    std::fs::write(&doc, "{").unwrap();
    assert_eq!(keys_saved(data.path()), ["kept"]);
    assert!(bind_another(data.path()));
    assert_eq!(keys_saved(data.path()), ["added", "kept"]);
}

#[test]
fn a_confirmed_profile_move_keeps_the_group_and_only_then_detaches_the_folder() {
    let data = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let (store, window) = mac("m");
    let group = shared_group(
        &store,
        &window,
        &[
            ("Docs", "https://docs.example/"),
            ("News", "https://news.example/"),
        ],
    );
    store
        .dispatch(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        })
        .unwrap();
    let work = store.snapshot().profile_order.last().cloned().unwrap();
    let folders = SharedFolders::new(data.path(), true, store.clone(), Weak::new());
    let made = create(&shared.path().to_string_lossy(), None, "Team Links").unwrap();
    let profile = ProfileId::new("default");
    let key = store.snapshot().groups[&group].pin_key().to_owned();
    let members = store.snapshot().groups[&group].tab_ids.len();
    folders.bind(&profile, &key, &made.path, Some(made.identity));
    let move_to = |to: ProfileId| Action::MoveGroupToProfile {
        group: group.clone(),
        profile: to,
        background: false,
        place: None,
    };
    assert_eq!(
        removed_group(&move_to(work.clone()), &store.snapshot()),
        Some(group.clone())
    );
    let refused =
        folders.remove_then_detach(&group, || store.dispatch(move_to(ProfileId::new("nobody"))));
    assert_eq!(refused, Removal::Failed);
    assert!(
        folders.bound(&profile, &key).is_some(),
        "a failed move keeps the folder"
    );
    let mut landed = None;
    let moved = folders.remove_then_detach(&group, || {
        let out = store.dispatch(move_to(work.clone()));
        landed = out.as_ref().ok().and_then(|o| o.group.clone());
        out
    });
    assert_eq!(moved, Removal::Detached);
    assert!(folders.bound(&profile, &key).is_none());
    let s = store.snapshot();
    let g = &s.groups[&landed.expect("the moved group")];
    assert!(g.pinned && g.profile_id == work);
    assert_eq!(g.tab_ids.len(), members);
    assert!(g.tab_ids.iter().all(|t| s.tabs[t].profile_id == work));
    assert!(!s.groups.contains_key(&group));
}

#[test]
fn two_macs_share_one_directory() {
    let data_a = tempfile::tempdir().unwrap();
    let data_b = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let (store_a, window_a) = mac("a");
    let (store_b, window_b) = mac("b");
    let group_a = shared_group(
        &store_a,
        &window_a,
        &[
            ("Docs", "https://docs.example/"),
            ("News", "https://news.example/"),
        ],
    );
    let group_b = shared_group(&store_b, &window_b, &[]);
    let a = SharedFolders::new(data_a.path(), true, store_a.clone(), Weak::new());
    let b = SharedFolders::new(data_b.path(), true, store_b.clone(), Weak::new());
    let made = create(&shared.path().to_string_lossy(), None, "Team Links").unwrap();
    let profile = ProfileId::new("default");
    let key_a = store_a.snapshot().groups[&group_a].pin_key().to_owned();
    let key_b = store_b.snapshot().groups[&group_b].pin_key().to_owned();
    a.bind(&profile, &key_a, &made.path, Some(made.identity));
    b.bind(&profile, &key_b, &made.path, Some(made.identity));
    a.round(&profile, &key_a);
    let files: HashSet<String> = std::fs::read_dir(&made.path)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        files.contains("Docs.webloc")
            && files.contains("News.webloc")
            && files.contains(sf::MANIFEST),
        "{files:?}"
    );
    assert_eq!(a.statuses()[0].state, SharedFolderState::Synced);
    b.round(&profile, &key_b);
    assert_eq!(
        links_in(&store_b, &group_b),
        vec![
            ("Docs".to_owned(), "https://docs.example/".to_owned()),
            ("News".to_owned(), "https://news.example/".to_owned())
        ]
    );
    let docs_tab = store_b.snapshot().groups[&group_b]
        .tab_ids
        .iter()
        .find(|id| store_b.snapshot().tabs[*id].pin_home() == "https://docs.example/")
        .cloned()
        .unwrap();
    assert!(store_b.snapshot().tabs[&docs_tab].page.is_asleep());
    b.round(&profile, &key_b);
    assert_eq!(
        links_in(&store_b, &group_b).len(),
        2,
        "a second round changes nothing"
    );
    std::fs::remove_file(Path::new(&made.path).join("News.webloc")).unwrap();
    b.round(&profile, &key_b);
    assert_eq!(
        links_in(&store_b, &group_b),
        vec![("Docs".to_owned(), "https://docs.example/".to_owned())]
    );
    a.round(&profile, &key_a);
    assert_eq!(
        links_in(&store_a, &group_a),
        vec![("Docs".to_owned(), "https://docs.example/".to_owned())]
    );
    let reloaded = load_folders(data_a.path()).unwrap();
    assert_eq!(reloaded.len(), 1);
    b.unbind(&profile, &key_b);
    assert!(b.statuses().is_empty());
}

const GIVE_UP: Duration = Duration::from_secs(20);

pub(crate) type Held = (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>);

pub(crate) fn hold(at: &Mutex<Option<Box<dyn FnOnce() + Send>>>) -> Held {
    let (reach, reached) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    *at.lock() = Some(Box::new(move || {
        let _ = reach.send(());
        let _ = released.recv();
    }));
    (reached, release)
}

#[test]
fn a_quit_never_waits_for_a_stuck_watcher() {
    let data = tempfile::tempdir().unwrap();
    let (store, _) = mac("w");
    for stuck_while_it_stops in [false, true] {
        let folders = SharedFolders::new(data.path(), true, store.clone(), Weak::new());
        let (mut reached, mut release) = hold(&folders.at_the_watcher);
        folders.start();
        reached.recv_timeout(GIVE_UP).unwrap();
        if stuck_while_it_stops {
            let first = release;
            (reached, release) = hold(&folders.at_the_watcher);
            folders.stop();
            first.send(()).unwrap();
            reached.recv_timeout(GIVE_UP).unwrap();
        }
        let deadline = Instant::now() + GIVE_UP;
        let stopped = folders.stop_by(deadline);
        assert!(Instant::now() < deadline, "it waited for the watcher");
        assert!(
            stopped.finished && stopped.succeeded,
            "stuck while it stops: {stuck_while_it_stops}: {stopped:?}"
        );
        release.send(()).unwrap();
        let mut plan = folders.plan.lock();
        while plan.watching != Worker::Gone {
            let late = folders.wake.wait_for(&mut plan, GIVE_UP).timed_out();
            assert!(!late, "the watcher's thread never ends");
        }
    }
}

#[test]
fn a_folder_syncs_while_the_watcher_is_stuck_and_catches_up_once_it_is_watched() {
    let data = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let (store, window) = mac("w");
    let group = shared_group(&store, &window, &[("Docs", "https://docs.example/")]);
    let folders = SharedFolders::new(data.path(), true, store.clone(), Weak::new());
    let made = create(&shared.path().to_string_lossy(), None, "Team Links").unwrap();
    let profile = ProfileId::new("default");
    let key = store.snapshot().groups[&group].pin_key().to_owned();
    assert!(folders.bind(&profile, &key, &made.path, Some(made.identity)));
    let comes = |what: &str, done: &dyn Fn() -> bool| {
        let until = Instant::now() + GIVE_UP;
        while !done() {
            assert!(Instant::now() < until, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let (reached, release) = hold(&folders.at_the_watcher);
    folders.start();
    reached.recv_timeout(GIVE_UP).unwrap();
    comes("nothing syncs while the watcher is stuck", &|| {
        folders.statuses()[0].state == SharedFolderState::Synced
    });
    assert!(Path::new(&made.path).join("Docs.webloc").exists());
    comes("the worker never rests", &|| {
        let plan = folders.plan.lock();
        plan.due.is_empty() && plan.check_local_at.is_none()
    });
    let news = ("News".to_owned(), "https://news.example/".to_owned());
    let file = Path::new(&made.path).join("News.webloc");
    std::fs::write(file, sf::webloc_text(&news.1, None)).unwrap();
    release.send(()).unwrap();
    comes("a change from before the watch is missed", &|| {
        links_in(&store, &group).contains(&news)
    });
    assert!(folders.stop_by(Instant::now() + GIVE_UP).finished);
}

#[test]
fn a_quit_still_waits_for_a_change_that_is_being_saved() {
    let data = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let (store, _) = mac("w");
    let folders = SharedFolders::new(data.path(), true, store, Weak::new());
    let made = create(&shared.path().to_string_lossy(), None, "Team Links").unwrap();
    let (reached, release) = hold(&folders.after_save_snapshot);
    let binding = folders.clone();
    let profile = ProfileId::new("default");
    let bind =
        std::thread::spawn(move || binding.bind(&profile, "key", &made.path, Some(made.identity)));
    reached.recv_timeout(GIVE_UP).unwrap();
    assert!(!folders.stop_by(Instant::now()).finished, "it isn't saved");
    release.send(()).unwrap();
    assert!(folders.stop_by(Instant::now() + GIVE_UP).finished);
    assert!(bind.join().unwrap());
    assert_eq!(load_folders(data.path()).unwrap().len(), 1);
}

#[derive(Clone, Copy, Debug)]
enum Event {
    AChangeBegins,
    AChangeEnds,
    TheWorkerSyncs,
    TheWorkerEnds,
    TheWatchBegins,
    TheWatchEnds,
    TheQuitAsks,
}

const EVENTS: [Event; 7] = [
    Event::AChangeBegins,
    Event::AChangeEnds,
    Event::TheWorkerSyncs,
    Event::TheWorkerEnds,
    Event::TheWatchBegins,
    Event::TheWatchEnds,
    Event::TheQuitAsks,
];

type State = (bool, u32, bool, Worker, Worker, bool);

fn state_after(events: &[Event], store: &Arc<BrowserStore>, data: &Path) -> State {
    let folders = SharedFolders::new(data, true, store.clone(), Weak::new());
    let mut changes = Vec::new();
    let mut settled = false;
    for event in events {
        match event {
            Event::AChangeBegins => {
                let closed = folders.mutations.lock().closed;
                let admitted = folders.admit();
                assert_eq!(admitted.is_none(), closed, "{events:?}");
                assert!(!(settled && admitted.is_some()), "a late save: {events:?}");
                changes.extend(admitted);
            }
            Event::AChangeEnds => drop(changes.pop()),
            Event::TheWorkerSyncs => folders.plan.lock().syncing = Worker::Running,
            Event::TheWorkerEnds => folders.plan.lock().syncing = Worker::Gone,
            Event::TheWatchBegins => folders.plan.lock().watching = Worker::Running,
            Event::TheWatchEnds => folders.plan.lock().watching = Worker::Gone,
            Event::TheQuitAsks => {
                let syncing = folders.plan.lock().syncing == Worker::Running;
                let finished = folders.stop_by(Instant::now()).finished;
                assert_eq!(finished, changes.is_empty() && !syncing, "{events:?}");
                settled |= finished;
            }
        }
        let in_flight = folders.mutations.lock().in_flight;
        assert_eq!(in_flight as usize, changes.len(), "{events:?}");
        assert!(!settled || in_flight == 0, "unsaved: {events:?}");
    }
    let mutations = folders.mutations.lock();
    let plan = folders.plan.lock();
    let (closed, in_flight) = (mutations.closed, mutations.in_flight);
    (
        closed,
        in_flight,
        plan.stop,
        plan.syncing,
        plan.watching,
        settled,
    )
}

#[test]
fn no_change_begins_after_a_quit_was_told_that_everything_is_saved() {
    let data = tempfile::tempdir().unwrap();
    let (store, _) = mac("w");
    let mut seen = HashSet::from([state_after(&[], &store, data.path())]);
    let mut paths: Vec<Vec<Event>> = vec![Vec::new()];
    while let Some(path) = paths.pop() {
        for event in EVENTS {
            let next = [path.as_slice(), &[event]].concat();
            let state = state_after(&next, &store, data.path());
            if state.1 <= 2 && seen.insert(state) {
                paths.push(next);
            }
        }
    }
    let quits = seen.iter().filter(|state| state.2).count();
    assert_eq!((seen.len(), quits), (28, 16), "{seen:?}");
}
