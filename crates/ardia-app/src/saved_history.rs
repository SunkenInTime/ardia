use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ardia_engine::{BrowserEngine, EngineError};
use ardia_state::closed::{
    HistoryKeys, cleared_histories_of, drop_history_keys_in_use, without_left_histories,
};
use ardia_state::omnibox::url::same_page;
use ardia_state::tabs::Tab;
use ardia_state::{ProfileId, TabId};
use serde_json::{Value, json};

use crate::coordinator::AppCoordinator;
use crate::idle_profiles::profile_dir_on_disk;

pub const HISTORY_FOLDER: &str = "Ardia Tab History";
pub const CLEARED_MARKER: &str = "Ardia Tab History Cleared";
pub const MAX_SAVED_HISTORY_BYTES: u64 = 32 * 1024 * 1024;
pub const LAUNCH_HISTORY_RESTORED: &str = "launch_history_restored";
pub const LAUNCH_HISTORY_MISSING: &str = "launch_history_missing";
pub const REOPEN_HISTORY_FROM_FILE: &str = "reopen_history_from_file";
const READ_IN_PLACE_BYTES: u64 = 64 * 1024;

#[derive(Debug, Default)]
pub(crate) struct HistoryPages(HashMap<TabId, bool>);

impl HistoryPages {
    pub(crate) fn bind(&mut self, tab: &TabId) {
        self.0.insert(tab.clone(), true);
    }

    pub(crate) fn unload(&mut self, tab: &TabId) {
        if let Some(bound) = self.0.get_mut(tab) {
            *bound = false;
        }
    }

    pub(crate) fn is_bound(&self, tab: &TabId) -> bool {
        self.0.get(tab).copied().unwrap_or_default()
    }

    pub(crate) fn forget(&mut self, tab: &TabId) {
        self.0.remove(tab);
    }

    pub(crate) fn retain(&mut self, listed: impl Fn(&TabId) -> bool) {
        self.0.retain(|tab, _| listed(tab));
    }
}

pub fn history_file(profile_dir: &Path, tab: &TabId) -> PathBuf {
    let name: String = tab
        .as_str()
        .bytes()
        .map(|byte| format!("{byte:02X}"))
        .collect();
    profile_dir.join(HISTORY_FOLDER).join(name)
}

pub fn generation_of(reply: &Value, profile_dir: &Path) -> Option<String> {
    if let Some(generation) = reply.get("generation").and_then(Value::as_str) {
        return Some(generation.to_owned());
    }
    if reply.get("fromMarker").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let marker = profile_dir.join(CLEARED_MARKER);
    match std::fs::read_to_string(&marker) {
        Ok(saved) => Some(saved.trim().to_owned()),
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(_) => None,
    }
}

pub fn saved_state(bytes: &[u8], url: &str, generation: &str) -> Option<String> {
    let saved: Value = serde_json::from_slice(bytes).ok()?;
    if saved.get("version").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    let state = saved
        .get("state")
        .and_then(Value::as_str)
        .filter(|state| !state.is_empty())?;
    let matches = |key: &str| {
        saved
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|saved_url| same_page(saved_url, url))
    };
    if !(matches("url") || matches("virtualUrl")) {
        return None;
    }
    (saved.get("generation").and_then(Value::as_str) == Some(generation)).then(|| state.to_owned())
}

fn read_capped(file: &Path) -> Option<Vec<u8>> {
    crate::opened_file::read_regular(
        file,
        MAX_SAVED_HISTORY_BYTES,
        crate::opened_file::Links::Refuse,
    )
    .filter(|bytes| !bytes.is_empty())
}

fn retire_history_file(
    profile_dir: &Path,
    key: &TabId,
    tab: &TabId,
    adopt: bool,
) -> std::io::Result<()> {
    let source = history_file(profile_dir, key);
    let target = history_file(profile_dir, tab);
    if adopt && std::fs::symlink_metadata(&target).is_err() {
        return std::fs::rename(source, target);
    }
    match std::fs::remove_file(source) {
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

impl AppCoordinator {
    pub(crate) fn tag_for_restore(&self, tab: &TabId, session: i32) {
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()).filter(|tab| !tab.is_incognito()) else {
            return;
        };
        let (Some(engine), Some(folder)) =
            (self.engine(), self.service_profile_dir(&listed.profile_id))
        else {
            return;
        };
        let reply = engine.call_service(
            "ac_tab_restore_tag",
            &folder,
            &json!({ "tab": session, "key": tab.as_str() }).to_string(),
        );
        self.spawn(async move {
            if let Err(problem) = reply.await {
                log::debug!("the page couldn't be tagged for reopening: {problem}");
            }
        });
    }

    pub(crate) fn begin_restore(&self, tab: &TabId) -> u64 {
        let mut bridge = self.bridge.lock();
        bridge.next_restore += 1;
        let generation = bridge.next_restore;
        bridge.runtime_mut(tab).engine.pending_restore = Some(generation);
        generation
    }

    pub(crate) fn end_restore(&self, tab: &TabId, generation: u64) -> bool {
        let mut bridge = self.bridge.lock();
        let Some(runtime) = bridge.tab_runtime.get_mut(tab) else {
            return false;
        };
        let current = runtime.engine.pending_restore == Some(generation);
        if current {
            runtime.engine.pending_restore = None;
        }
        current
    }

    pub(crate) fn forget_closed_histories(&self, mut keys: HistoryKeys) {
        let state = self.store().snapshot();
        drop_history_keys_in_use(&state, &mut keys);
        let mut folders: BTreeMap<String, HistoryKeys> = BTreeMap::new();
        for (profile, key) in keys {
            let folder = crate::reconcile::canonical_profile_folder(&state, &profile);
            folders.entry(folder).or_default().push((profile, key));
        }
        for (folder, keys) in folders {
            self.forget_closed_histories_in(folder, keys);
        }
    }

    pub(crate) fn forget_waiting_histories(&self, profile: &ProfileId) {
        let waiting = self
            .store()
            .read(|state| cleared_histories_of(state, profile));
        if !waiting.is_empty() {
            self.forget_closed_histories(waiting);
        }
    }

    fn forget_closed_histories_in(&self, folder: String, mut keys: HistoryKeys) {
        let Some(engine) = self.engine().filter(|engine| engine.is_started()) else {
            return;
        };
        let open = keys
            .iter()
            .filter_map(|(profile, _)| self.engine_profile(profile))
            .find(|id| engine.profile_info(*id).is_ok_and(|info| !info.destroyed));
        if open.is_none() && crate::idle_profiles::folder_known_missing(engine.as_ref(), &folder) {
            return;
        }
        let me = self.weak();
        self.spawn(async move {
            let loaded = match open {
                Some(profile) => Ok(profile),
                None if me.upgrade().is_none_or(|app| app.is_shutting_down()) => {
                    log::info!(
                        "Ardia is quitting: cleared closed tabs stay in an unopened profile"
                    );
                    return;
                }
                None => engine.load_profile(&folder).await,
            };
            let profile = match loaded {
                Ok(profile) => profile,
                Err(problem) => {
                    log::warn!("cleared closed tabs stay in an unopened profile: {problem}");
                    return;
                }
            };
            let path = match (me.upgrade(), engine.profile_info(profile)) {
                (Some(app), Ok(info)) => {
                    let state = app.store().snapshot();
                    drop_history_keys_in_use(&state, &mut keys);
                    let on_disk = profile_dir_on_disk(engine.as_ref(), &info.path);
                    keys.retain(|(_, key)| {
                        state.tab(key).is_none_or(|tab| {
                            !tab.page.has_page()
                                && app.saves_no_history(&on_disk, &TabId::new(key))
                        })
                    });
                    Some(info.path)
                }
                (None, _) => return,
                (Some(_), Err(problem)) => {
                    log::warn!("cleared closed tabs stay in an unreadable profile: {problem}");
                    None
                }
            };
            if let Some(path) = path
                && !keys.is_empty()
            {
                let named: Vec<&str> = keys.iter().map(|(_, key)| key.as_str()).collect();
                let forgotten = engine.call_service(
                    "ac_tab_restore_forget_keys",
                    &path,
                    &json!({ "keys": named }).to_string(),
                );
                match forgotten.await {
                    Ok(_) => {
                        if let Some(app) = me.upgrade() {
                            app.store()
                                .edit(|state| Some((without_left_histories(state, &keys)?, ())));
                        }
                    }
                    Err(EngineError::MissingService(_)) => {
                        log::debug!("this engine can't forget closed tabs by key");
                    }
                    Err(problem) => {
                        log::warn!("the engine kept cleared closed tabs: {problem}");
                    }
                }
            }
            if open.is_none()
                && let Some(me) = me.upgrade()
            {
                me.leave_to_idle_sweep(folder, profile);
            }
        });
    }

    fn saves_no_history(&self, folder: &Path, tab: &TabId) -> bool {
        self.engine_tab(tab).is_none()
            && matches!(history_file(folder, tab).try_exists(), Ok(false))
    }

    pub(crate) fn finish_reopen_restore(
        &self,
        tab: &TabId,
        key: &TabId,
        generation: u64,
        saved: Option<Value>,
        folder: &str,
        engine: &Arc<dyn BrowserEngine>,
    ) -> bool {
        let state = saved.as_ref().and_then(|reply| reply.get("state"));
        let taken = state
            .and_then(Value::as_str)
            .is_some_and(|state| !state.is_empty());
        let current = self.bridge.lock().runtime(tab).engine.pending_restore == Some(generation);
        let snapshot = self.store().snapshot();
        let listed = snapshot.tab(tab.as_str()).filter(|_| current && !taken);
        if listed.is_some_and(|listed| self.restore_saved_history(listed, key, engine)) {
            return false;
        }
        let restored = self.finish_restore(tab, generation, saved);
        if restored && taken {
            self.retire_saved_history(
                &profile_dir_on_disk(engine.as_ref(), folder),
                key,
                tab,
                false,
            );
        }
        restored
    }

    pub(crate) fn retire_saved_history(
        &self,
        folder: &Path,
        key: &TabId,
        tab: &TabId,
        adopt: bool,
    ) {
        if key == tab || self.store().snapshot().tab(key.as_str()).is_some() {
            return;
        }
        if let Err(problem) = retire_history_file(folder, key, tab, adopt) {
            log::debug!("{tab} couldn't retire the saved history of {key}: {problem}");
        }
    }

    pub(crate) fn never_had_a_page(&self, listed: &Tab) -> bool {
        listed.restored_at.is_none()
            && self.store().ids().made(listed.id.as_str())
            && !self
                .bridge
                .lock()
                .lifecycle
                .history_pages
                .0
                .contains_key(&listed.id)
    }

    pub(crate) fn restore_saved_history(
        &self,
        listed: &Tab,
        key: &TabId,
        engine: &Arc<dyn BrowserEngine>,
    ) -> bool {
        let tab = listed.id.clone();
        let user_load = listed.live.navigation.is_some();
        if user_load
            || (*key != tab && self.store().snapshot().tab(key.as_str()).is_some())
            || listed.is_incognito()
            || listed.url.is_empty()
            || ardia_ui::pages::is_internal(&listed.url)
            || self.bridge.lock().lifecycle.history_pages.is_bound(&tab)
            || (*key == tab && self.never_had_a_page(listed))
        {
            return false;
        }
        let Some(folder) = self.service_profile_dir(&listed.profile_id) else {
            return false;
        };
        let profile_dir = profile_dir_on_disk(engine.as_ref(), &folder);
        let file = history_file(&profile_dir, key);
        let Some(size) = std::fs::metadata(&file)
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| meta.len())
        else {
            return false;
        };
        let restore = self.begin_restore(&tab);
        let generation = engine.call_service("ac_tab_history_generation", &folder, "{}");
        let read_in_place = (size <= READ_IN_PLACE_BYTES).then(|| read_capped(&file));
        let reading = if read_in_place.is_none() {
            let (done, read) = futures::channel::oneshot::channel();
            std::thread::Builder::new()
                .name("ardia-tab-history".into())
                .spawn(move || {
                    let _ = done.send(read_capped(&file));
                })
                .ok()
                .map(|_| read)
        } else {
            None
        };
        let url = listed.url.clone();
        let key = key.clone();
        let me = self.weak();
        self.spawn(async move {
            let generation = generation
                .await
                .ok()
                .and_then(|reply| generation_of(&reply, &profile_dir));
            let bytes = match (read_in_place, reading) {
                (Some(bytes), _) => bytes,
                (None, Some(read)) => read.await.ok().flatten(),
                (None, None) => None,
            };
            let state = match (bytes, generation) {
                (Some(bytes), Some(generation)) => saved_state(&bytes, &url, &generation),
                _ => None,
            };
            if let Some(me) = me.upgrade() {
                let own = key == tab;
                if state.is_none() && own {
                    ardia_telemetry::counts::count(LAUNCH_HISTORY_MISSING);
                }
                if me.finish_restore(&tab, restore, state.map(|state| json!({ "state": state })))
                    && !own
                {
                    ardia_telemetry::counts::count(REOPEN_HISTORY_FROM_FILE);
                    me.retire_saved_history(&profile_dir, &key, &tab, true);
                }
            }
        });
        true
    }
}

#[cfg(test)]
mod forget_tests;
#[cfg(test)]
mod quit_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use ardia_state::actions::Action;

    #[cfg(unix)]
    #[test]
    fn saved_history_is_read_from_its_own_file_only() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, b"saved history").unwrap();
        let file = dir.path().join("7461622D6178");
        std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
        assert_eq!(read_capped(&file), None, "a link isn't followed");
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, b"saved history").unwrap();
        assert_eq!(read_capped(&file).as_deref(), Some(&b"saved history"[..]));
        std::fs::write(&file, b"").unwrap();
        assert_eq!(
            read_capped(&file),
            None,
            "an empty file has nothing to restore"
        );
    }

    #[test]
    fn history_files_are_named_by_the_tab_id_in_hex() {
        let file = history_file(Path::new("/p"), &TabId::new("tab-ax"));
        assert_eq!(file, Path::new("/p/Ardia Tab History/7461622D6178"));
    }

    #[test]
    fn saved_history_needs_the_same_page_version_and_generation() {
        let saved = json!({"version": 1, "state": "AAAA", "url": "https://x.com/home#top", "virtualUrl": "https://x.com/", "generation": "g1"}).to_string();
        let bytes = saved.as_bytes();
        assert_eq!(
            saved_state(bytes, "https://x.com/home", "g1").as_deref(),
            Some("AAAA")
        );
        assert_eq!(
            saved_state(bytes, "https://x.com/", "g1").as_deref(),
            Some("AAAA")
        );
        assert_eq!(saved_state(bytes, "https://x.com/explore", "g1"), None);
        assert_eq!(saved_state(bytes, "https://x.com/home", "g2"), None);
        let old =
            json!({"version": 2, "state": "AAAA", "url": "https://x.com/home", "generation": "g1"})
                .to_string();
        assert_eq!(
            saved_state(old.as_bytes(), "https://x.com/home", "g1"),
            None
        );
        assert_eq!(saved_state(b"not json", "https://x.com/home", "g1"), None);
    }

    fn forgotten(world: &crate::tab_lifecycle::tests::World) -> Vec<Vec<String>> {
        world.pump();
        let calls = world.engine.calls().into_iter();
        calls
            .filter_map(|call| match call {
                ardia_engine::mock::MockCall::Service {
                    name,
                    profile_dir,
                    args,
                } if name == "ac_tab_restore_forget_keys" => {
                    assert!(!profile_dir.is_empty());
                    serde_json::from_value(args["keys"].clone()).ok()
                }
                _ => None,
            })
            .collect()
    }

    fn close(world: &crate::tab_lifecycle::tests::World, tab: &TabId) {
        world.app.dispatch_quietly(Action::CloseTabs {
            tabs: vec![tab.clone()],
            last_closes_window: false,
        });
        world.pump();
    }

    fn clear(world: &crate::tab_lifecycle::tests::World) {
        let cleared = Action::ClearRecentlyClosed { window: None };
        world.app.dispatch_action(cleared).expect("a clear");
    }

    #[test]
    fn a_clear_tells_the_engine_once_and_never_names_an_open_sleeping_tab() {
        let world = crate::tab_lifecycle::tests::World::new(2);
        world
            .engine
            .set_service_handler("ac_tab_restore_forget_keys", |_, _| {
                Ok(json!({ "tabs": 1 }))
            });
        let [closed, asleep] = [&world.hidden[0], &world.hidden[1]];
        world.app.dispatch_quietly(Action::SleepTabs {
            tabs: vec![asleep.clone()],
        });
        close(&world, closed);
        clear(&world);
        assert_eq!(forgotten(&world), [[closed.to_string()]]);
        clear(&world);
        assert_eq!(forgotten(&world).len(), 1, "nothing was left to clear");
    }

    #[test]
    fn a_clear_names_the_page_a_pin_left_until_the_engine_has_forgotten_it() {
        let world = crate::tab_lifecycle::tests::World::new(1);
        let works = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let answers = works.clone();
        world
            .engine
            .set_service_handler("ac_tab_restore_forget_keys", move |_, _| {
                if answers.load(std::sync::atomic::Ordering::Relaxed) {
                    return Ok(json!({ "tabs": 1 }));
                }
                Err(EngineError::BadReply("not now".into()))
            });
        let pin = world.hidden[0].clone();
        let store = world.app.store();
        let act = |action: Action| store.dispatch(action).expect("an action");
        act(Action::SetPin {
            tab: pin.clone(),
            pin: Some(ardia_state::model::TabPin::Row),
        });
        act(Action::UpdatePage {
            tab: pin.clone(),
            update: ardia_state::actions::PageUpdate {
                url: Some("https://away.example/".into()),
                ..Default::default()
            },
        });
        let window = store.snapshot().window_order[0].clone();
        act(Action::CloseWindow { window });
        act(Action::OpenWindow {
            kind: ardia_state::windows::WindowKind::Main,
            profile: None,
            url: Some("https://again.example/".into()),
            frame: None,
        });
        let times_named = || {
            let named = forgotten(&world).concat();
            named.iter().filter(|key| **key == pin.to_string()).count()
        };
        let left = || {
            let state = world.app.store().snapshot();
            let mut rows = state.closed.left_histories.iter();
            usize::from(rows.any(|row| row.key == pin.as_str()))
        };
        clear(&world);
        assert_eq!((times_named(), left()), (1, 1), "the engine refused");
        works.store(true, std::sync::atomic::Ordering::Relaxed);
        clear(&world);
        assert_eq!((times_named(), left()), (2, 0), "the engine forgot it");
        clear(&world);
        assert_eq!((times_named(), left()), (2, 0), "nothing is left to forget");
    }

    #[test]
    fn cleared_tabs_the_engine_refused_are_named_again_when_their_profile_opens() {
        let world = crate::tab_lifecycle::tests::World::new(2);
        let works = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let answers = works.clone();
        world
            .engine
            .set_service_handler("ac_tab_restore_forget_keys", move |_, _| {
                if answers.load(std::sync::atomic::Ordering::Relaxed) {
                    return Ok(json!({ "tabs": 1 }));
                }
                Err(EngineError::BadReply("not now".into()))
            });
        let (tab, profile) = (world.hidden[0].clone(), ProfileId::default_profile());
        let reopen = || {
            world.app.bridge.lock().profiles.forget(&profile);
            world.app.resolve_profile(&profile).expect("the profile");
            world.app.poll_parked();
        };
        let left = || world.app.store().snapshot().closed.left_histories.len();
        close(&world, &tab);
        reopen();
        assert_eq!(forgotten(&world), Vec::<Vec<String>>::new(), "not cleared");
        clear(&world);
        assert_eq!((forgotten(&world).len(), left()), (1, 1), "refused");
        works.store(true, std::sync::atomic::Ordering::Relaxed);
        reopen();
        let named = [[tab.to_string()], [tab.to_string()]];
        assert_eq!(
            (forgotten(&world), left()),
            (named.map(Vec::from).into(), 0)
        );
        reopen();
        assert_eq!(forgotten(&world).len(), 2, "nothing waits any more");
    }

    #[test]
    fn keys_that_came_back_into_use_before_the_call_are_left_out() {
        for reopened in [false, true] {
            let world = crate::tab_lifecycle::tests::World::new(1);
            world
                .engine
                .set_service_handler("ac_tab_restore_forget_keys", |_, _| {
                    Ok(json!({ "tabs": 1 }))
                });
            let tab = world.hidden[0].clone();
            close(&world, &tab);
            let before = world.app.store().snapshot();
            let waiting = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let queue = waiting.clone();
            world
                .app
                .attach_spawner(move |task| queue.borrow_mut().push(task));
            clear(&world);
            assert_eq!(forgotten(&world), Vec::<Vec<String>>::new());
            if reopened {
                world.app.store().edit(|state| {
                    let mut next = state.clone();
                    next.closed = before.closed.clone();
                    Some((next, ()))
                });
                world
                    .app
                    .dispatch_quietly(Action::ReopenClosed { window: None });
                assert!(world.app.store().snapshot().closed.tabs.is_empty());
            }
            for task in waiting.take() {
                let _ = futures::FutureExt::now_or_never(task);
            }
            let named = if reopened {
                vec![]
            } else {
                vec![vec![tab.to_string()]]
            };
            assert_eq!(forgotten(&world), named, "reopened: {reopened}");
        }
    }

    #[test]
    fn a_tab_that_waits_for_the_engines_answer_during_a_clear_keeps_its_history() {
        let world = crate::tab_lifecycle::tests::World::new(2);
        let engine = &world.engine;
        engine.set_service_handler("ac_tab_restore_forget_keys", |_, _| {
            Ok(json!({ "tabs": 1 }))
        });
        engine.set_service_handler("ac_tab_restore_forget", |_, _| Ok(json!({})));
        engine.set_service_handler("ac_tab_restore_take", |_, _| {
            Ok(json!({
                "state": r#"["https://before.example/","https://hidden-0.example/"]"#,
                "entry": 41,
            }))
        });
        let [returning, closed] = [&world.hidden[0], &world.hidden[1]];
        close(&world, closed);
        close(&world, returning);
        let state = world.app.store().snapshot();
        let keys = ardia_state::closed::history_keys_to_clear(&state, None);
        engine.gate().hold_services(&["ac_tab_restore_take"]);
        world
            .app
            .dispatch_quietly(Action::ReopenClosed { window: None });
        world.pump();
        let held = engine.gate().held();
        assert_eq!(held.len(), 1, "the tab waits for its history");
        clear(&world);
        world.app.forget_closed_histories(keys);
        let named = forgotten(&world);
        assert_eq!(named, [[closed.to_string()], [closed.to_string()]]);
        assert!(engine.gate().release(held[0].id));
        world.app.poll_parked();
        world.pump();
        let state = world.app.store().snapshot();
        let back = state
            .tabs
            .values()
            .find(|tab| tab.url == "https://hidden-0.example/")
            .expect("the tab is back");
        let page = world.app.engine_tab(&back.id).expect("a page");
        assert_eq!(engine.navigation_entries(page).unwrap().len(), 2);
    }

    #[test]
    fn a_closed_pin_is_named_only_when_it_has_no_saved_history_of_its_own() {
        for saved in [false, true] {
            let world = crate::tab_lifecycle::tests::World::new(1);
            let dir = tempfile::tempdir().unwrap();
            world.engine.set_profile_root(dir.path().to_string_lossy());
            world.app.bridge.lock().profile_paths.clear();
            world
                .engine
                .set_service_handler("ac_tab_restore_forget_keys", |_, _| {
                    Ok(json!({ "tabs": 1 }))
                });
            let pin = world.hidden[0].clone();
            world.app.dispatch_quietly(Action::SetPin {
                tab: pin.clone(),
                pin: Some(ardia_state::model::TabPin::Row),
            });
            close(&world, &pin);
            let state = world.app.store().snapshot();
            assert!(
                state.tab(pin.as_str()).is_some(),
                "a closed pin stays listed"
            );
            assert_eq!(state.closed.tabs.len(), 1);
            if saved {
                let file = history_file(&dir.path().join("Default"), &pin);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, "{}").unwrap();
            }
            clear(&world);
            let named = if saved {
                vec![]
            } else {
                vec![vec![pin.to_string()]]
            };
            assert_eq!(forgotten(&world), named);
        }
    }

    #[test]
    fn a_clear_opens_a_sleeping_profile_but_never_once_ardia_is_quitting() {
        for quitting in [false, true] {
            let world = crate::tab_lifecycle::tests::World::new(1);
            let (app, engine) = (&world.app, &world.engine);
            let dir = tempfile::tempdir().unwrap();
            engine.set_profile_root(dir.path().to_string_lossy());
            app.bridge.lock().profile_paths.clear();
            engine.set_service_handler("ac_tab_restore_forget_keys", |_, _| {
                Ok(json!({ "tabs": 1 }))
            });
            let made = app.dispatch_action(Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            });
            let work = made.unwrap().profile.unwrap();
            let state = app.store().snapshot();
            let folder = crate::reconcile::canonical_profile_folder(&state, &work);
            let path = dir.path().join(folder);
            std::fs::create_dir_all(&path).unwrap();
            let path = path.to_string_lossy().into_owned();
            assert!(!engine.profile_loaded_at(&path), "the profile is asleep");
            let waiting = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let queue = waiting.clone();
            app.attach_spawner(move |task| queue.borrow_mut().push(task));
            app.forget_closed_histories(vec![(work, "closed".into())]);
            if quitting {
                app.quit_now();
            }
            for task in waiting.take() {
                let _ = futures::FutureExt::now_or_never(task);
            }
            assert_eq!(engine.profile_loaded_at(&path), !quitting);
            let named = if quitting {
                vec![]
            } else {
                vec![vec!["closed".to_owned()]]
            };
            assert_eq!(forgotten(&world), named, "quitting: {quitting}");
        }
    }

    #[test]
    fn an_engine_without_the_call_is_left_alone() {
        let world = crate::tab_lifecycle::tests::World::new(1);
        close(&world, &world.hidden[0]);
        clear(&world);
        world.pump();
        let state = world.app.store().snapshot();
        assert!(state.closed.tabs.is_empty());
        assert!(state.windows.values().all(|w| w.chrome.toasts.is_empty()));
    }

    #[test]
    fn the_generation_falls_back_to_the_cleared_marker() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            generation_of(&json!({"generation": "abc"}), dir.path()).as_deref(),
            Some("abc")
        );
        assert_eq!(
            generation_of(&json!({"fromMarker": true}), dir.path()).as_deref(),
            Some("")
        );
        std::fs::write(dir.path().join(CLEARED_MARKER), "  42\n").unwrap();
        assert_eq!(
            generation_of(&json!({"fromMarker": true}), dir.path()).as_deref(),
            Some("42")
        );
        assert_eq!(generation_of(&json!({"error": "x"}), dir.path()), None);
    }
}
