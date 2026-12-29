use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use ui::plugins::disclosure::AccessToggle;

use super::contributions::SCRIPTS_NAME;
use super::extensions;
use super::fake_engine::{FakeEngine, PLUGIN, WAIT, fake_id, manager, plugin};
use super::manager::Manager;
use super::safe_mode::SafeModeReason;
use super::suspension::SET_ENABLED;

fn styled_extension_plugin(data: &Path) {
    plugin(data, json!({}));
    let dir = data.join("Plugins").join(PLUGIN);
    let manifest = json!({
        "manifest": 3, "id": PLUGIN, "name": "Ext Only", "main": "main.ts",
        "capabilities": { "extensions": true, "scripts": ["https://example.com/*"] },
        "contributes": {
            "extensions": [{ "name": "companion", "path": "ext" }],
            "styles": [{ "id": "page", "matches": ["https://example.com/*"], "css": ["styles/page.css"] }]
        },
    });
    std::fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
    std::fs::create_dir_all(dir.join("styles")).unwrap();
    std::fs::write(dir.join("styles/page.css"), "body { color: red; }").unwrap();
}

fn started(manager: &Arc<Manager>) {
    manager.discover();
    assert_eq!(
        manager.set_grant(PLUGIN, AccessToggle::Enabled, true),
        Ok(true)
    );
    manager.enable(PLUGIN).expect("it starts");
    assert!(manager.settle_extensions(WAIT));
}

fn owned(manager: &Arc<Manager>, name: &str) -> Vec<(String, String)> {
    let pillars = manager.pillars(PLUGIN).expect("it runs");
    pillars
        .owned()
        .into_iter()
        .filter(|owned| owned.name == name)
        .map(|owned| (owned.profile, owned.id))
        .collect()
}

fn all_on(engine: &FakeEngine, ids: &[(String, String)], on: bool) -> bool {
    ids.iter()
        .all(|(profile, id)| engine.enabled(profile, id) == on)
}

fn users_own(engine: &FakeEngine, profile: &str) -> String {
    let id = fake_id("the user's own extension");
    engine
        .installed
        .lock()
        .entry(profile.to_owned())
        .or_default()
        .push((id.clone(), "/Users/me/ext".into()));
    id
}

#[test]
fn safe_mode_pauses_and_resumes_bundled_and_page_script_extensions_without_removing_them() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    styled_extension_plugin(data.path());
    let engine = FakeEngine::with_profiles(&["Default"]);
    let mine = users_own(&engine, "Default");
    let manager = manager(data.path(), config.path(), &engine, false);
    started(&manager);
    let bundled = owned(&manager, "companion");
    let scripts = owned(&manager, SCRIPTS_NAME);
    assert_eq!((bundled.len(), scripts.len()), (1, 1));
    let both: Vec<_> = bundled.iter().chain(&scripts).cloned().collect();
    let installs = engine.calls_to(extensions::INSTALL);
    let ids_before = engine.ids("Default");

    assert!(manager.enter_safe_mode(SafeModeReason::Chord));
    assert!(manager.settle_extensions(WAIT));
    assert!(all_on(&engine, &both, false), "Safe Mode turns them off");
    assert!(
        engine.enabled("Default", &mine),
        "the user's own is untouched"
    );
    assert_eq!(engine.ids("Default"), ids_before, "nothing is uninstalled");

    assert_eq!(manager.exit_safe_mode(), Ok(1));
    assert!(manager.settle_extensions(WAIT));
    assert!(all_on(&engine, &both, true), "leaving turns them back on");
    assert!(engine.enabled("Default", &mine));
    assert_eq!(engine.ids("Default"), ids_before);
    assert_eq!(
        engine.calls_to(extensions::UNINSTALL),
        0,
        "their storage survives"
    );
    assert_eq!(engine.calls_to(extensions::INSTALL), installs);
    assert_eq!(engine.calls_to(SET_ENABLED), 4, "two off, two back on");
    manager.shutdown();
}

#[test]
fn an_extension_the_user_had_turned_off_stays_off_after_safe_mode() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    styled_extension_plugin(data.path());
    let engine = FakeEngine::with_profiles(&["Default"]);
    let manager = manager(data.path(), config.path(), &engine, false);
    started(&manager);
    let bundled = owned(&manager, "companion");
    let scripts = owned(&manager, SCRIPTS_NAME);
    let (profile, id) = bundled[0].clone();
    engine.disabled.lock().insert((profile.clone(), id.clone()));

    assert!(manager.enter_safe_mode(SafeModeReason::Inspector));
    assert!(manager.settle_extensions(WAIT));
    assert!(all_on(&engine, &scripts, false));
    assert_eq!(manager.exit_safe_mode(), Ok(1));
    assert!(manager.settle_extensions(WAIT));
    assert!(all_on(&engine, &scripts, true));
    assert!(
        !engine.enabled(&profile, &id),
        "Safe Mode only turns back on what it turned off"
    );
    assert_eq!(engine.calls_to(extensions::UNINSTALL), 0);
    manager.shutdown();
}

#[test]
fn booting_into_safe_mode_keeps_extensions_installed_and_pauses_a_profile_that_loads_later() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    styled_extension_plugin(data.path());
    let engine = FakeEngine::with_profiles(&["Default", "Profile 1"]);
    let first = manager(data.path(), config.path(), &engine, true);
    started(&first);
    let all: Vec<_> = owned(&first, "companion")
        .into_iter()
        .chain(owned(&first, SCRIPTS_NAME))
        .collect();
    assert_eq!(all.len(), 4);
    first.shutdown();
    *engine.profiles.lock() = vec!["Default".to_owned()];

    let next = manager(data.path(), config.path(), &engine, true);
    assert!(next.enter_safe_mode(SafeModeReason::Flag));
    next.start();
    assert!(next.settle_extensions(WAIT));
    assert!(!next.is_running(PLUGIN));
    let (default, later): (Vec<_>, Vec<_>) = all
        .iter()
        .cloned()
        .partition(|(profile, _)| profile == "Default");
    assert!(all_on(&engine, &default, false));
    assert!(
        all_on(&engine, &later, true),
        "its profile isn't loaded yet"
    );

    engine.profiles.lock().push("Profile 1".to_owned());
    next.profiles_changed();
    assert!(next.settle_extensions(WAIT));
    assert!(
        all_on(&engine, &later, false),
        "a late profile is paused too"
    );
    assert_eq!(
        engine.total(),
        4,
        "Safe Mode boots with every extension kept"
    );

    assert_eq!(next.exit_safe_mode(), Ok(1));
    assert!(next.settle_extensions(WAIT));
    assert!(next.is_running(PLUGIN));
    assert!(all_on(&engine, &all, true));
    assert_eq!(engine.calls_to(extensions::UNINSTALL), 0);
    next.shutdown();
}

#[test]
fn a_quit_in_safe_mode_is_remembered_and_the_next_normal_launch_turns_them_back_on() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    styled_extension_plugin(data.path());
    let engine = FakeEngine::with_profiles(&["Default"]);
    let mine = users_own(&engine, "Default");
    let first = manager(data.path(), config.path(), &engine, true);
    started(&first);
    let all: Vec<_> = owned(&first, "companion")
        .into_iter()
        .chain(owned(&first, SCRIPTS_NAME))
        .collect();
    let (profile, id) = all[0].clone();
    engine
        .disabled
        .lock()
        .insert(("Default".to_owned(), mine.clone()));
    assert!(first.enter_safe_mode(SafeModeReason::Chord));
    assert!(first.settle_extensions(WAIT));
    first.shutdown();
    assert!(all_on(&engine, &all, false));

    let again = manager(data.path(), config.path(), &engine, true);
    assert!(again.enter_safe_mode(SafeModeReason::Flag));
    again.start();
    assert!(again.settle_extensions(WAIT));
    assert!(
        all_on(&engine, &all, false),
        "a Safe Mode boot keeps them off"
    );
    again.shutdown();

    let normal = manager(data.path(), config.path(), &engine, true);
    normal.start();
    assert!(normal.settle_extensions(WAIT));
    assert!(normal.is_running(PLUGIN));
    assert!(engine.enabled(&profile, &id));
    assert!(all_on(&engine, &all, true), "a normal launch resumes them");
    assert!(
        !engine.enabled("Default", &mine),
        "the user's own extension is never touched"
    );
    assert_eq!(engine.calls_to(extensions::UNINSTALL), 0);
    normal.shutdown();
}
