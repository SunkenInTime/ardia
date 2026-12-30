use super::*;
use engine::{BrowserEngine, MockBrowserEngine};
use state::ids::IdGen;

use super::actions::SCRIPTED_REMOVAL;
use crate::race_lab::GIVE_UP;
use held_file::HeldFile;

#[path = "../../tests/integration/held_file.rs"]
mod held_file;

struct Mac {
    app: Arc<AppCoordinator>,
    engine: Arc<MockBrowserEngine>,
    group: GroupId,
    members: Vec<state::TabId>,
    key: String,
    _data: tempfile::TempDir,
    _shared: tempfile::TempDir,
}

fn mac(launch: &str, held_doc: bool) -> (Mac, Option<HeldFile>) {
    let data = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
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
    let s = store.snapshot();
    let (mut next, group) = with_shared_group(&s, &window, "Team Links", store.ids(), 1).unwrap();
    let mut members = Vec::new();
    for url in ["https://docs.example/", "https://news.example/"] {
        let id = state::TabId::from(store.ids().next("t"));
        let mut tab = state::tabs::Tab::new(
            id.clone(),
            window.clone(),
            ProfileId::new("default"),
            url,
            1,
        );
        tab.pinned_url = Some(url.to_owned());
        Arc::make_mut(&mut next.tabs).insert(id.clone(), Arc::new(tab));
        let groups = Arc::make_mut(&mut next.groups);
        Arc::make_mut(groups.get_mut(&group).unwrap())
            .tab_ids
            .push(id.clone());
        Arc::make_mut(Arc::make_mut(&mut next.windows).get_mut(&window).unwrap())
            .tab_ids
            .push(id.clone());
        members.push(id);
    }
    store.replace(next);
    let key = store.snapshot().groups[&group].pin_key().to_owned();
    let mut bound = HashMap::new();
    bound.insert(
        ("default".to_owned(), key.clone()),
        Folder {
            path: shared.path().to_string_lossy().into_owned(),
            base: Vec::new(),
            added_at: 1,
            identity: None,
        },
    );
    save_folders(data.path(), &bound, None).unwrap();
    let held = held_doc.then(|| hold_sync_doc(data.path()));
    let engine = Arc::new(MockBrowserEngine::started());
    let shared_engine: Arc<dyn BrowserEngine> = engine.clone();
    let app = AppCoordinator::new(
        store,
        shared_engine,
        crate::CoordinatorConfig {
            data_dir: Some(data.path().to_path_buf()),
            scratch: true,
            ..crate::CoordinatorConfig::default()
        },
    );
    app.set_waker(|| {});
    app.start();
    let mac = Mac {
        app,
        engine,
        group,
        members,
        key,
        _data: data,
        _shared: shared,
    };
    mac.pump();
    (mac, held)
}

fn hold_sync_doc(dir: &Path) -> HeldFile {
    let doc = json!({"v": 1, "enabled": false, "deviceId": "dev"});
    HeldFile::new(dir, "sync.json", doc.to_string())
}

impl Mac {
    fn pump(&self) {
        crate::test_fixtures::settle(&self.app);
    }

    fn pump_until(&self, done: impl Fn(&Mac) -> bool) {
        let deadline = Instant::now() + GIVE_UP;
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting");
            self.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn bound(&self) -> bool {
        crate::sync_engine::ui_bridge::shared_folders(&self.app)
            .is_some_and(|f| f.bound(&ProfileId::new("default"), &self.key).is_some())
    }

    fn has_group(&self) -> bool {
        self.app.store.snapshot().groups.contains_key(&self.group)
    }
}

fn script(answer: bool) {
    SCRIPTED_REMOVAL.set(Some((answer, 0)));
}

fn asked() -> usize {
    SCRIPTED_REMOVAL.get().unwrap().1
}

#[test]
fn removing_a_shared_group_while_sync_gets_ready_waits_and_then_asks() {
    script(false);
    let (mac, held) = mac("guard-cold", true);
    let held = held.unwrap();
    assert!(crate::sync_engine::ui_bridge::shared_folders(&mac.app).is_none());
    let _ = mac.app.dispatch_action(Action::DeleteGroup {
        group: mac.group.clone(),
    });
    mac.pump();
    assert!(mac.has_group(), "the group is deleted before anyone asked");
    assert_eq!(asked(), 0);
    held.let_go();
    mac.pump_until(|mac| crate::sync_engine::ui_bridge::shared_folders(&mac.app).is_some());
    mac.pump_until(|_| asked() == 1);
    mac.pump();
    assert!(mac.has_group(), "Cancel keeps the group");
    assert!(mac.bound(), "Cancel keeps the folder");
    mac.app.begin_shutdown();
}

#[test]
fn shared_folders_run_and_can_be_removed_without_the_sync_engine() {
    script(true);
    let (mac, held) = mac("guard-alone", true);
    let held = held.unwrap();
    let folders = SharedFolders::new(
        mac._data.path(),
        true,
        mac.app.store.clone(),
        mac.app.weak(),
    );
    crate::sync_engine::ui_bridge::start_shared_folders(&mac.app, folders);
    assert!(mac.bound());
    let _ = mac.app.dispatch_action(Action::DeleteGroup {
        group: mac.group.clone(),
    });
    mac.pump_until(|_| asked() == 1);
    mac.pump_until(|mac| !mac.has_group() && !mac.bound());
    assert!(crate::sync_engine::ui_bridge::running(&mac.app).is_none());
    held.let_go();
    mac.app.begin_shutdown();
}

#[test]
fn a_confirmed_removal_waiting_on_a_page_keeps_the_folder_until_the_group_goes() {
    script(true);
    let (mac, _) = mac("guard-leave", false);
    mac.pump_until(|mac| mac.bound());
    let member = mac.members[0].clone();
    let _ = mac.app.dispatch_action(Action::ActivateTab {
        tab: member.clone(),
    });
    mac.pump();
    let live = mac.app.engine_tab(&member).expect("a live member tab");
    mac.engine.set_asks_before_leaving(live, true).unwrap();

    let _ = mac.app.dispatch_action(Action::DeleteGroup {
        group: mac.group.clone(),
    });
    mac.pump_until(|mac| mac.engine.leave_prompts() == vec![live]);
    assert_eq!(asked(), 1);
    assert!(mac.has_group());
    assert!(mac.bound(), "the folder detached while the page still asks");
    assert!(mac.engine.answer_leave_prompt(live, false));
    mac.pump();
    assert!(mac.has_group(), "Stay keeps the group");
    assert!(mac.bound(), "Stay keeps the folder");

    let _ = mac.app.dispatch_action(Action::DeleteGroup {
        group: mac.group.clone(),
    });
    mac.pump_until(|mac| mac.engine.leave_prompts() == vec![live]);
    assert_eq!(asked(), 2, "a fresh removal asks again");
    assert!(mac.bound());
    assert!(mac.engine.answer_leave_prompt(live, true));
    mac.pump_until(|mac| !mac.has_group());
    mac.pump_until(|mac| !mac.bound());
    assert_eq!(
        asked(),
        2,
        "leaving the page doesn't ask about the folder twice"
    );
    mac.app.begin_shutdown();
}

#[test]
fn the_ardia_command_refuses_to_close_a_shared_tab_the_window_is_switching_to() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let (mac, _) = mac("command-while-switching", false);
    mac.pump_until(Mac::bound);
    let act = |action| mac.app.dispatch_action(action).unwrap();
    let page = mac.members[0].clone();
    act(Action::ActivateTab { tab: page.clone() });
    mac.pump();
    let opened = act(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(ProfileId::new("default")),
        url: Some("https://front.example/".into()),
        frame: None,
    });
    let second = opened.window.unwrap();
    mac.pump();
    let state = mac.app.store.snapshot();
    let front = state.active_tab(second.as_str()).unwrap().id.clone();
    let mut tabs = state.tabs.values();
    let copy = tabs.find(|t| t.window_id == second && t.pin_key() == page.as_str());
    let tab = copy.expect("the other window shows the folder").id.clone();
    let tasks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = tasks.clone();
    mac.app
        .attach_spawner(move |task| sink.borrow_mut().push(task));
    mac.app
        .dispatch_action(Action::ActivateTab { tab })
        .unwrap();
    assert_eq!(
        mac.app
            .store
            .snapshot()
            .active_tab(second.as_str())
            .unwrap()
            .id,
        front
    );
    let params = serde_json::json!({ "command": "closeTab", "window": second.as_str() });
    let problem = mac.app.answer_control("run", &params).unwrap_err();
    assert_eq!(problem.code, "refused", "{}", problem.message);
    mac.pump();
    let state = mac.app.store.snapshot();
    assert!(
        state.tabs[&page].page.has_page(),
        "the shared page stays open"
    );
    assert!(state.tabs.contains_key(&front));
}
