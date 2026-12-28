use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ardia_engine::mock::MockCall;
use ardia_engine::{BrowserEngine, EngineBackend};
use ardia_state::actions::Action;
use ardia_state::model::TabPin;
use ardia_state::tabs::Tab;
use ardia_state::{ProfileId, TabId};
use ardia_ui::settings::data::SettingsQuery;
use serde_json::json;

use super::{DataFolder, is_linked_folder, profile_dir_on_disk, same_folder_in};
use crate::saved_history::history_file;
use crate::tab_lifecycle::tests::World;

const BACKENDS: [(EngineBackend, &str); 2] = [
    (EngineBackend::Windows, "Ardia work"),
    (EngineBackend::Linux, "Profile work"),
];
const PAGE: &str = "https://hidden-0.example/";

struct Work {
    world: World,
    profile: ProfileId,
    on_disk: PathBuf,
    _data: tempfile::TempDir,
}

impl Work {
    fn on((backend, folder): (EngineBackend, &str)) -> Self {
        let world = World::on(backend, 1, |_| {});
        let data = tempfile::tempdir().unwrap();
        world.engine.set_profile_root(data.path().to_string_lossy());
        world.app.bridge.lock().profile_paths.clear();
        let profile = ProfileId::new("work");
        world
            .app
            .dispatch_action(Action::CreateProfileAs {
                id: profile.clone(),
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .unwrap();
        world.app.resolve_profile(&profile).expect("a profile");
        let on_disk = data.path().join(folder);
        std::fs::create_dir_all(&on_disk).unwrap();
        Self {
            world,
            profile,
            on_disk,
            _data: data,
        }
    }

    fn save_history(&self, key: &TabId) -> PathBuf {
        let file = history_file(&self.on_disk, key);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let saved = json!({
            "version": 1,
            "state": format!(r#"["https://before.example/","{PAGE}"]"#),
            "url": PAGE,
            "generation": "g",
        });
        std::fs::write(&file, saved.to_string()).unwrap();
        file
    }

    fn install(&self, id: &str) {
        let package = self.on_disk.join("Extensions").join(id).join("2.1_0");
        write(
            &package.join("manifest.json"),
            r#"{"name": "__MSG_name__", "default_locale": "en", "version": "2.1", "chrome_url_overrides": {"newtab": "dial.html"}}"#,
        );
        write(
            &package.join("_locales/en/messages.json"),
            r#"{"name": {"message": "Speed Dial"}}"#,
        );
        let listed = json!({"extensions": [
            {"id": id, "name": "__MSG_name__", "enabled": true, "version": "2.1"},
        ]});
        self.world
            .engine
            .set_service_handler("ac_extensions_list", move |_, _| Ok(listed.clone()));
    }

    fn wait_for<T>(&self, what: &str, read: impl Fn(&Self) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.world.app.poll_parked();
            self.world.pump();
            if let Some(found) = read(self) {
                return found;
            }
            assert!(Instant::now() < deadline, "{what} never came");
            std::thread::yield_now();
        }
    }
}

fn write(file: &Path, text: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

#[test]
fn a_profile_is_read_from_the_folder_its_engine_keeps_it_in() {
    for (backend, work, capital) in [
        (EngineBackend::Windows, "Ardia work", "Ardia _57ork"),
        (EngineBackend::Linux, "Profile work", "Profile Work"),
        (EngineBackend::Mac, "Profile work", "Profile Work"),
    ] {
        let engine = ardia_engine::MockBrowserEngine::started().reporting(backend);
        let data = Path::new("data").join("Chromium");
        for (named, stored) in [
            ("Default", "Default"),
            ("Profile work", work),
            ("Profile Work", capital),
            ("private-1@Work", "private-1@Work"),
        ] {
            let dir = data.join(named);
            assert_eq!(
                profile_dir_on_disk(&engine, dir.to_str().unwrap()),
                data.join(stored)
            );
        }
    }
}

#[test]
fn a_reopened_tab_gets_the_history_its_profile_saved() {
    for backend in BACKENDS {
        let work = Work::on(backend);
        let app = &work.world.app;
        work.world
            .engine
            .set_service_handler("ac_tab_history_generation", |_, _| {
                Ok(json!({ "generation": "g" }))
            });
        let tab = work.world.hidden[0].clone();
        app.bridge.lock().lifecycle.history_pages.unload(&tab);
        let listed = Tab {
            profile_id: work.profile.clone(),
            ..Tab::clone(app.store().snapshot().tab(tab.as_str()).unwrap())
        };
        work.save_history(&TabId::new("closed"));
        let engine: Arc<dyn BrowserEngine> = work.world.engine.clone();
        assert!(
            app.restore_saved_history(&listed, &TabId::new("closed"), &engine),
            "{backend:?}"
        );
    }
}

#[test]
fn clearing_closed_tabs_spares_a_listed_tab_with_its_own_history() {
    for backend in BACKENDS {
        let work = Work::on(backend);
        let (app, engine) = (&work.world.app, &work.world.engine);
        engine.set_service_handler("ac_tab_restore_forget_keys", |_, _| {
            Ok(json!({ "tabs": 1 }))
        });
        let pin = work.world.hidden[0].clone();
        app.dispatch_quietly(Action::SetPin {
            tab: pin.clone(),
            pin: Some(TabPin::Row),
        });
        app.dispatch_quietly(Action::CloseTabs {
            tabs: vec![pin.clone()],
            last_closes_window: false,
        });
        work.world.pump();
        assert!(app.store().snapshot().tab(pin.as_str()).is_some());
        work.save_history(&pin);
        app.dispatch_action(Action::ClearRecentlyClosed { window: None })
            .unwrap();
        work.world.pump();
        let before = engine.calls().len();
        app.forget_closed_histories(vec![(work.profile.clone(), pin.to_string())]);
        work.world.pump();
        let forgotten = engine.calls().into_iter().skip(before).any(|call| {
            matches!(call, MockCall::Service { name, .. } if name == "ac_tab_restore_forget_keys")
        });
        assert!(!forgotten, "{backend:?}");
    }
}

#[test]
fn installed_extensions_show_their_names_and_new_tab_pages() {
    for backend in BACKENDS {
        let work = Work::on(backend);
        let id = "c".repeat(32);
        work.install(&id);
        let query = SettingsQuery::Extensions(work.profile.clone());
        let listed = work.wait_for("the extensions", |work| {
            work.world.app.settings_value_of(&query)
        });
        assert_eq!(listed["extensions"][0]["name"], "Speed Dial", "{backend:?}");
        work.world.app.fetch_extensions(&work.profile);
        let page = work.wait_for("the New Tab pages", |work| {
            let bridge = work.world.app.bridge.lock();
            let list = bridge.new_tab_pages.listed(&work.profile)?;
            Some(list[0].new_tab_page.clone())
        });
        assert_eq!(page.as_deref(), Some("dial.html"), "{backend:?}");
    }
}

#[test]
fn two_profiles_are_one_folder_only_when_the_engine_keeps_them_in_one() {
    for (backend, [upper, lower]) in [
        (EngineBackend::Windows, ["Ardia _57ork", "Ardia work"]),
        (EngineBackend::Linux, ["Profile Work", "Profile work"]),
    ] {
        let data = tempfile::tempdir().unwrap();
        let engine = ardia_engine::MockBrowserEngine::started().reporting(backend);
        engine.set_profile_root(data.path().to_string_lossy());
        for folder in [upper, lower] {
            std::fs::create_dir_all(data.path().join(folder)).unwrap();
        }
        std::fs::write(data.path().join(upper).join("seen"), "").unwrap();
        let one = data.path().join(lower).join("seen").exists();
        let folder = DataFolder::of(&engine);
        assert_eq!(
            same_folder_in(folder.as_ref(), "Profile Work", "Profile work"),
            one,
            "{backend:?}"
        );
        assert!(!is_linked_folder(folder.as_ref(), "Profile Work"));
    }
}
