use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use ardia_ui::plugins::disclosure::AccessToggle;
use parking_lot::{Condvar, Mutex};
use serde_json::json;

use super::super::fake_engine::{FakeEngine, PLUGIN, WAIT, manager, plugin};
use super::tests::{reloads, started, tracked};
use super::*;

fn approved(manager: &Arc<Manager>, id: &str) {
    manager.discover();
    assert_eq!(manager.set_grant(id, AccessToggle::Enabled, true), Ok(true));
}

fn watched(manager: &Arc<Manager>) -> Arc<HotReloader> {
    let hot = HotReloader::new(manager);
    hot.track(manager.hot_targets());
    assert!(hot.idle(WAIT));
    assert!(manager.settle_extensions(WAIT));
    hot
}

#[test]
fn a_plugin_that_never_started_comes_up_when_the_fix_is_saved() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    plugin(data.path(), json!({}));
    let dir = data.path().join("Plugins").join(PLUGIN);
    std::fs::write(dir.join("main.ts"), "throw new Error('typo');\n").unwrap();
    let engine = FakeEngine::with_profiles(&["Default"]);
    let manager = manager(data.path(), config.path(), &engine, false);
    approved(&manager, PLUGIN);
    assert!(manager.enable(PLUGIN).is_err());
    let hot = watched(&manager);
    assert_eq!(hot.tracked(), vec![PLUGIN.to_owned()]);

    std::fs::write(dir.join("main.ts"), "export const fixed = 1;\n").unwrap();
    let plan = hot.rescan(PLUGIN).expect("the fix is seen");
    assert_eq!(apply(&manager, PLUGIN, &plan), Ok(()));
    assert!(manager.is_running(PLUGIN));
    assert!(manager.settle_extensions(WAIT));
    manager.shutdown();
}

#[test]
fn a_manifest_that_stops_parsing_stays_watched_until_it_parses_again() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    plugin(data.path(), json!({}));
    let engine = FakeEngine::with_profiles(&["Default"]);
    let manager = manager(data.path(), config.path(), &engine, false);
    started(&manager, PLUGIN);
    let hot = watched(&manager);
    let dir = manager.running(PLUGIN).unwrap().dir.clone();
    let good = std::fs::read_to_string(dir.join("plugin.json")).unwrap();

    std::fs::write(dir.join("plugin.json"), "{ not json").unwrap();
    let plan = hot.rescan(PLUGIN).expect("the broken save is seen");
    assert!(apply(&manager, PLUGIN, &plan).is_err());
    assert!(!manager.is_running(PLUGIN));
    hot.track(manager.hot_targets());
    assert!(hot.idle(WAIT));
    assert_eq!(
        hot.tracked(),
        vec![PLUGIN.to_owned()],
        "an enabled plugin with a broken plugin.json is still watched"
    );

    std::fs::write(dir.join("plugin.json"), good).unwrap();
    let plan = hot.rescan(PLUGIN).expect("the fix is seen");
    assert!(plan.restarts_runtime());
    assert_eq!(apply(&manager, PLUGIN, &plan), Ok(()));
    assert!(manager.is_running(PLUGIN));
    assert!(manager.settle_extensions(WAIT));
    manager.shutdown();
}

struct Gate {
    closed: Mutex<bool>,
    opened: Condvar,
    blocking: Mutex<bool>,
    entered: Mutex<Option<Sender<String>>>,
}

impl Gate {
    fn scanner(self: &Arc<Self>) -> Scanner {
        let gate = Arc::clone(self);
        Arc::new(move |dir: &Path| {
            if *gate.blocking.lock() {
                if let Some(entered) = gate.entered.lock().as_ref() {
                    let name = std::thread::current().name().unwrap_or("").to_owned();
                    let _ = entered.send(name);
                }
                let mut closed = gate.closed.lock();
                while *closed {
                    gate.opened.wait(&mut closed);
                }
            }
            Fingerprint::scan(dir)
        })
    }

    fn open(&self) {
        *self.closed.lock() = false;
        self.opened.notify_all();
    }
}

#[test]
fn scans_run_on_the_worker_and_stopping_never_waits_for_one() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    plugin(data.path(), json!({}));
    let engine = FakeEngine::with_profiles(&["Default"]);
    let manager = manager(data.path(), config.path(), &engine, false);
    started(&manager, PLUGIN);
    let (entered, inside) = channel();
    let gate = Arc::new(Gate {
        closed: Mutex::new(true),
        opened: Condvar::new(),
        blocking: Mutex::new(false),
        entered: Mutex::new(Some(entered)),
    });
    let hot = HotReloader::build(&manager, true, gate.scanner());
    hot.track(vec![tracked(&manager, PLUGIN)]);
    assert!(hot.idle(WAIT));
    manager.install_hot(Arc::clone(&hot));
    *gate.blocking.lock() = true;
    let dir = manager.running(PLUGIN).unwrap().dir.clone();
    std::fs::write(dir.join("main.ts"), "export const v = 3;\n").unwrap();
    hot.noticed(&[shown(&dir)], Instant::now());

    let thread = inside.recv_timeout(WAIT).expect("the rescan starts");
    assert_eq!(thread, WORKER, "the timer thread never scans");
    assert!(hot.working());
    let stopping = Instant::now();
    hot.stop();
    assert!(
        hot.settle(Instant::now() + Duration::from_secs(1))
            .is_empty()
    );
    hot.track(vec![tracked(&manager, PLUGIN)]);
    let closing = Instant::now();
    manager.shutdown();
    assert!(
        stopping.elapsed() < Duration::from_secs(2),
        "stop and shutdown took {:?} while a scan was busy",
        stopping.elapsed()
    );
    assert!(closing.elapsed() < super::super::manager::SHUTDOWN_BUDGET);

    gate.open();
    let deadline = Instant::now() + WAIT;
    while hot.working() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!hot.working(), "the worker lets go once its scan ends");
    assert!(hot.tracked().is_empty());
}

#[test]
fn a_quit_counts_a_scan_as_running_until_it_has_ended() {
    for in_time in [false, true] {
        let data = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        plugin(data.path(), json!({}));
        let engine = FakeEngine::with_profiles(&["Default"]);
        let manager = manager(data.path(), config.path(), &engine, false);
        started(&manager, PLUGIN);
        let (entered, inside) = channel();
        let gate = Arc::new(Gate {
            closed: Mutex::new(true),
            opened: Condvar::new(),
            blocking: Mutex::new(true),
            entered: Mutex::new(Some(entered)),
        });
        let hot = HotReloader::build(&manager, true, gate.scanner());
        manager.install_hot(Arc::clone(&hot));
        hot.track(vec![tracked(&manager, PLUGIN)]);
        inside.recv_timeout(WAIT).expect("the scan starts");
        let limit = if in_time {
            WAIT
        } else {
            Duration::from_millis(300)
        };
        let quitting = Arc::clone(&manager);
        let closing = std::thread::spawn(move || quitting.shutdown_by(Instant::now() + limit));
        if in_time {
            let asked = Instant::now();
            while !hot.stopped() && asked.elapsed() < WAIT {
                std::thread::yield_now();
            }
            assert!(hot.stopped(), "the quit stops hot reload");
            gate.open();
        }
        let closed = closing.join().unwrap();
        gate.open();
        assert_eq!(closed.ended, in_time);
        assert!(hot.idle(WAIT));
    }
}

#[test]
fn a_quit_never_waits_for_an_extension_copy_that_an_ended_scan_asked_for() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    plugin(data.path(), json!({}));
    let engine = FakeEngine::with_profiles(&["Default"]);
    let manager = manager(data.path(), config.path(), &engine, false);
    started(&manager, PLUGIN);
    let dir = manager.running(PLUGIN).unwrap().dir.clone();
    std::fs::write(dir.join("ext/bg.js"), "2").unwrap();
    let (entered, copying) = channel();
    let (release, held) = channel::<()>();
    let held = Mutex::new(held);
    engine.on_call(move |_, _, _, _| {
        let _ = entered.send(());
        let _ = held.lock().recv();
        None
    });
    let hot = HotReloader::build(&manager, true, Arc::new(Fingerprint::scan));
    manager.install_hot(Arc::clone(&hot));
    hot.track(vec![tracked(&manager, PLUGIN)]);
    copying
        .recv_timeout(WAIT)
        .expect("the scan asks for a copy");
    assert!(hot.idle(WAIT), "the scan has ended");
    let closing = Instant::now();
    let closed = manager.shutdown_by(closing + WAIT);
    let waited = closing.elapsed();
    drop(release);
    assert!(!closed.ended, "the copy still runs");
    assert!(waited < WAIT, "the quit waited {waited:?} for the copy");
    assert!(manager.settle_extensions(WAIT));
    assert!(manager.shutdown_by(Instant::now() + WAIT).ended);
}

const WHOLE: &str = "whole";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saved {
    Nothing,
    Main,
    Import,
    Bare,
    Style,
    Manifest,
    Extension,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moment {
    BeforeTheStart,
    BeforeTheFirstLook,
    AfterTheFirstLook,
}

fn whole_manifest(version: &str) -> String {
    json!({
        "manifest": 3, "id": WHOLE, "name": "Whole", "version": version, "main": "main.ts",
        "capabilities": { "extensions": true, "scripts": ["https://example.com/*"] },
        "contributes": {
            "extensions": [{ "name": "companion", "path": "ext" }],
            "styles": [{ "id": "page", "matches": ["https://example.com/*"], "css": ["page.css"] }],
        },
    })
    .to_string()
}

fn whole_plugin(data: &Path) -> std::path::PathBuf {
    let dir = data.join("Plugins").join(WHOLE);
    std::fs::create_dir_all(dir.join("ext")).unwrap();
    for (file, text) in [
        ("plugin.json", whole_manifest("1.0.0").as_str()),
        (
            "main.ts",
            "import { lib } from './lib';\nimport { bare } from './bare';\nexport const main = lib + bare;\n",
        ),
        ("lib.ts", "export const lib = 1;\n"),
        ("bare", "export const bare = 1;\n"),
        ("page.css", "body { color: red; }"),
        ("ext/bg.js", "self.saved = 'first';\n"),
        (
            "ext/manifest.json",
            r#"{"manifest_version":3,"name":"E","version":"1","background":{"service_worker":"bg.js"}}"#,
        ),
    ] {
        std::fs::write(dir.join(file), text).unwrap();
    }
    dir
}

fn save(dir: &Path, saved: Saved) {
    let manifest = whole_manifest("1.0.1");
    let (file, text) = match saved {
        Saved::Nothing => return,
        Saved::Main => ("main.ts", "export const main = 2;\n"),
        Saved::Import => ("lib.ts", "export const lib = 2;\n"),
        Saved::Bare => ("bare", "export const bare = 2;\n"),
        Saved::Style => ("page.css", "body { color: teal; }"),
        Saved::Manifest => ("plugin.json", manifest.as_str()),
        Saved::Extension => ("ext/bg.js", "self.saved = 'second';\n"),
    };
    std::fs::write(dir.join(file), text).unwrap();
}

fn runs_what_was_saved(saved: Saved, moment: Moment) {
    let case = format!("{saved:?} {moment:?}");
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let dir = whole_plugin(data.path());
    let engine = FakeEngine::with_profiles(&["Default"]);
    let manager = manager(data.path(), config.path(), &engine, false);
    if moment == Moment::BeforeTheStart {
        save(&dir, saved);
    }
    started(&manager, WHOLE);
    let first = manager.running(WHOLE).unwrap();
    let reloaded = reloads(&engine);
    if moment == Moment::BeforeTheFirstLook {
        save(&dir, saved);
    }
    let hot = watched(&manager);
    if moment == Moment::AfterTheFirstLook {
        save(&dir, saved);
        if let Some(plan) = hot.rescan(WHOLE) {
            assert_eq!(apply(&manager, WHOLE, &plan), Ok(()), "{case}");
        }
    }
    assert!(manager.settle_extensions(WAIT), "{case}");
    let running = manager.running(WHOLE).unwrap();
    let late = moment != Moment::BeforeTheStart;
    let restarts = matches!(
        saved,
        Saved::Main | Saved::Import | Saved::Bare | Saved::Manifest
    );
    assert_eq!(!Arc::ptr_eq(&first, &running), late && restarts, "{case}");
    let version = if saved == Saved::Manifest {
        "1.0.1"
    } else {
        "1.0.0"
    };
    assert_eq!(running.manifest.version, version, "{case}");
    let css = manager.pillars(WHOLE).unwrap().scripts.lock().styles[0]
        .css
        .clone();
    let teal = saved == Saved::Style;
    assert_eq!(css.contains("teal"), teal, "{case}");
    if !restarts {
        let expected = usize::from(late && saved == Saved::Extension);
        let companion = |engine: &FakeEngine| reloads(engine) - reloaded;
        assert!(companion(&engine) >= expected, "{case}");
        let idle = saved == Saved::Nothing || !late;
        assert!(
            !idle || companion(&engine) == 0,
            "{case} reloaded for nothing"
        );
    }
    let staged = super::super::staging::staged_dir(data.path(), WHOLE, "companion").unwrap();
    let bg = std::fs::read_to_string(staged.join("bg.js")).unwrap();
    let newer = saved == Saved::Extension;
    assert_eq!(bg.contains("second"), newer, "{case}: {bg}");
    manager.shutdown();
}

#[test]
fn a_save_at_any_moment_around_the_start_ends_up_running() {
    for saved in [
        Saved::Nothing,
        Saved::Main,
        Saved::Import,
        Saved::Bare,
        Saved::Style,
        Saved::Manifest,
        Saved::Extension,
    ] {
        for moment in [
            Moment::BeforeTheStart,
            Moment::BeforeTheFirstLook,
            Moment::AfterTheFirstLook,
        ] {
            runs_what_was_saved(saved, moment);
        }
    }
}

#[test]
fn a_fix_saved_before_the_first_look_starts_a_plugin_that_failed() {
    for (broken, fixed) in [
        ("main.ts", "export const main = 2;\n"),
        ("lib.ts", "export const lib = 2;\n"),
    ] {
        let data = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let dir = whole_plugin(data.path());
        match broken {
            "main.ts" => std::fs::write(dir.join(broken), "throw new Error('typo');\n").unwrap(),
            _ => std::fs::remove_file(dir.join(broken)).unwrap(),
        }
        let engine = FakeEngine::with_profiles(&["Default"]);
        let manager = manager(data.path(), config.path(), &engine, false);
        approved(&manager, WHOLE);
        assert!(manager.enable(WHOLE).is_err(), "{broken}");
        std::fs::write(dir.join(broken), fixed).unwrap();
        let _hot = watched(&manager);
        assert!(manager.is_running(WHOLE), "the fix in {broken} was missed");
        assert!(manager.settle_extensions(WAIT));
        manager.shutdown();
    }
}

fn official_plugin(data: &Path, manager: &Arc<Manager>) -> std::path::PathBuf {
    official_plugin_with(data, manager, |_| {})
}

fn official_plugin_with(
    data: &Path,
    manager: &Arc<Manager>,
    change: impl FnOnce(&Path),
) -> std::path::PathBuf {
    let dir = manager.official_root().join(WHOLE);
    std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
    std::fs::rename(whole_plugin(data), &dir).unwrap();
    change(&dir);
    let mut entry = super::super::command_line_fixtures_tests::entry(b"", None);
    entry.name = WHOLE.to_owned();
    manager.set_official_catalog(vec![entry]);
    let digest = crate::plugins::official::tree_pinned(&dir).unwrap();
    let receipt =
        json!({ "sha256": "a".repeat(64), "version": "1.0.0", "digest": digest.payload() });
    let receipts = super::super::official::receipts_path(data);
    std::fs::create_dir_all(receipts.parent().unwrap()).unwrap();
    let stored = json!({ "version": 1, "plugins": { WHOLE: receipt } });
    std::fs::write(receipts, stored.to_string()).unwrap();
    dir
}

fn copied(data: &Path) -> std::path::PathBuf {
    let staged = super::super::staging::staged_dir(data, WHOLE, "companion");
    staged.unwrap().join("bg.js")
}

#[test]
fn an_edited_official_plugin_goes_back_through_its_check_at_any_moment() {
    for first_look_done in [false, true] {
        for saved in [Saved::Nothing, Saved::Main, Saved::Style, Saved::Extension] {
            let case = format!("{saved:?}, first look done: {first_look_done}");
            let data = tempfile::tempdir().unwrap();
            let config = tempfile::tempdir().unwrap();
            let engine = FakeEngine::with_profiles(&["Default"]);
            let manager = manager(data.path(), config.path(), &engine, false);
            let dir = official_plugin(data.path(), &manager);
            started(&manager, WHOLE);
            let untouched = saved == Saved::Nothing;
            let hot = if first_look_done {
                let hot = watched(&manager);
                save(&dir, saved);
                let plan = hot.rescan(WHOLE);
                assert_eq!(plan.is_none(), untouched, "{case}");
                if let Some(plan) = plan {
                    assert!(plan.restarts_runtime(), "{case}");
                    assert!(apply(&manager, WHOLE, &plan).is_err(), "{case}");
                }
                hot
            } else {
                save(&dir, saved);
                watched(&manager)
            };
            assert!(manager.settle_extensions(WAIT), "{case}");
            assert_eq!(manager.is_running(WHOLE), untouched, "{case}");
            let bg = std::fs::read_to_string(copied(data.path())).unwrap_or_default();
            assert!(
                !bg.contains("second"),
                "{case}: unchecked files reached the engine"
            );
            drop(hot);
            manager.shutdown();
        }
    }
}

#[test]
fn a_later_copy_of_an_official_extension_only_takes_the_files_that_were_checked() {
    type Edit = fn(&Path);
    let edits: [(&str, Edit); 4] = [
        ("nothing", |_| {}),
        ("edited", |dir| save(dir, Saved::Extension)),
        ("added", |dir| {
            std::fs::write(dir.join("ext/more.js"), "").unwrap();
        }),
        ("removed", |dir| {
            std::fs::remove_file(dir.join("ext/bg.js")).unwrap();
        }),
    ];
    for (case, edit) in edits {
        let data = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let engine = FakeEngine::with_profiles(&["Default"]);
        let manager = manager(data.path(), config.path(), &engine, false);
        let dir = official_plugin(data.path(), &manager);
        started(&manager, WHOLE);
        let first = std::fs::read(copied(data.path())).unwrap();
        let in_default = engine.ids("Default");
        edit(&dir);
        engine.profiles.lock().push("Work".to_owned());
        manager.profiles_changed();
        assert!(manager.settle_extensions(WAIT), "{case}");

        let refused = case != "nothing";
        let companions = |profile: &str| {
            let owned = manager.pillars(WHOLE).unwrap().owned();
            let named = |owned: &&super::super::staging::Owned| {
                owned.name == "companion" && owned.profile == profile
            };
            owned.iter().filter(named).count()
        };
        assert_eq!(companions("Work"), usize::from(!refused), "{case}");
        assert_eq!(companions("Default"), 1, "{case}");
        assert_eq!(engine.ids("Default"), in_default, "{case}");
        assert_eq!(std::fs::read(copied(data.path())).unwrap(), first, "{case}");
        assert!(!copied(data.path()).with_file_name("more.js").exists());
        let status = manager.pillars(WHOLE).unwrap().status().to_string();
        let said = status.contains(super::super::pillars::CHANGED_SINCE_ITS_CHECK);
        assert_eq!(said, refused, "{case}: {status}");
        manager.shutdown();
    }
}

fn declare_extension(dir: &Path, declared: &str, folder: &str) {
    std::fs::rename(dir.join("ext"), dir.join(folder)).unwrap();
    let manifest = std::fs::read_to_string(dir.join("plugin.json")).unwrap();
    let mut manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    manifest["contributes"]["extensions"][0]["path"] = json!(declared);
    std::fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
    let ext = dir.join(folder);
    std::fs::write(ext.join("icon.png"), "first").unwrap();
    let text = r#"{"manifest_version":3,"name":"E","version":"1","permissions":["storage"]}"#;
    std::fs::write(ext.join("manifest.json"), text).unwrap();
}

#[test]
fn an_extension_works_however_its_folder_is_spelled() {
    for (declared, folder) in [("ext", "ext"), (".ext", ".ext"), ("Ext", "eXt")] {
        for (official, first_look_done) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let case = format!("{declared} for {folder}, {official}, {first_look_done}");
            let data = tempfile::tempdir().unwrap();
            let config = tempfile::tempdir().unwrap();
            let engine = FakeEngine::with_profiles(&["Default"]);
            let manager = manager(data.path(), config.path(), &engine, false);
            let change = |dir: &Path| declare_extension(dir, declared, folder);
            let dir = if official {
                official_plugin_with(data.path(), &manager, change)
            } else {
                let dir = whole_plugin(data.path());
                change(&dir);
                dir
            };
            if !dir.join(declared).exists() {
                manager.discover();
                assert!(manager.enable(WHOLE).is_err(), "{case}");
                manager.shutdown();
                continue;
            }
            started(&manager, WHOLE);
            let icon = copied(data.path()).with_file_name("icon.png");
            let copy = || std::fs::read_to_string(&icon).unwrap_or_default();
            assert_eq!(copy(), "first", "{case}");
            let problems = manager.pillars(WHOLE).unwrap().status()["problems"].clone();
            assert_eq!(problems, json!([]), "{case}");
            let hot = first_look_done.then(|| watched(&manager));
            std::fs::write(dir.join(folder).join("icon.png"), "second").unwrap();
            let hot = hot.unwrap_or_else(|| watched(&manager));
            if first_look_done {
                let plan = hot.rescan(WHOLE).expect(&case);
                assert_eq!(plan.restarts_runtime(), official, "{case}");
                assert_eq!(apply(&manager, WHOLE, &plan).is_err(), official, "{case}");
            }
            assert!(manager.settle_extensions(WAIT), "{case}");
            assert_eq!(manager.is_running(WHOLE), !official, "{case}");
            assert_eq!(copy() == "second", !official, "{case}");
            manager.shutdown();
        }
    }
}

#[test]
fn a_page_style_inside_an_extension_is_refreshed_with_it() {
    for declared in ["ext/page.css", "Ext/page.css"] {
        for first_look_done in [false, true] {
            let case = format!("{declared}, first look done: {first_look_done}");
            let data = tempfile::tempdir().unwrap();
            let config = tempfile::tempdir().unwrap();
            let engine = FakeEngine::with_profiles(&["Default"]);
            let manager = manager(data.path(), config.path(), &engine, false);
            let dir = whole_plugin(data.path());
            let style = dir.join("ext/page.css");
            std::fs::write(&style, "body { color: red; }").unwrap();
            if !dir.join(declared).exists() {
                continue;
            }
            let manifest = whole_manifest("1.0.0").replace("page.css", declared);
            std::fs::write(dir.join("plugin.json"), manifest).unwrap();
            started(&manager, WHOLE);
            let first = manager.running(WHOLE).unwrap();
            let hot = first_look_done.then(|| watched(&manager));
            std::fs::write(&style, "body { color: teal; }").unwrap();
            let hot = hot.unwrap_or_else(|| watched(&manager));
            if first_look_done {
                let plan = hot.rescan(WHOLE).expect(&case);
                assert_eq!(apply(&manager, WHOLE, &plan), Ok(()), "{case}");
            }
            assert!(manager.settle_extensions(WAIT), "{case}");
            let shown = manager.pillars(WHOLE).unwrap().scripts.lock().styles[0]
                .css
                .clone();
            let copy = copied(data.path()).with_file_name("page.css");
            let copy = std::fs::read_to_string(copy).unwrap();
            assert!(shown.contains("teal"), "{case}: the page has {shown}");
            assert!(copy.contains("teal"), "{case}: the extension has {copy}");
            assert!(Arc::ptr_eq(&first, &manager.running(WHOLE).unwrap()));
            manager.shutdown();
        }
    }
}

#[test]
fn an_edit_is_noticed_after_the_extension_was_renamed_only_in_case() {
    let data = tempfile::tempdir().unwrap();
    let config = tempfile::tempdir().unwrap();
    let engine = FakeEngine::with_profiles(&["Default"]);
    let manager = manager(data.path(), config.path(), &engine, false);
    let dir = whole_plugin(data.path());
    declare_extension(&dir, ".ext", ".ext");
    started(&manager, WHOLE);
    let hot = watched(&manager);
    std::fs::rename(dir.join(".ext"), dir.join(".Ext")).unwrap();
    if !dir.join(".ext").exists() {
        manager.shutdown();
        return;
    }
    let plan = hot.rescan(WHOLE).expect("the rename is seen");
    assert_eq!(apply(&manager, WHOLE, &plan), Ok(()));
    hot.track(manager.hot_targets());
    assert!(hot.idle(WAIT));
    assert!(manager.settle_extensions(WAIT));
    std::fs::write(dir.join(".Ext/icon.png"), "second").unwrap();
    let plan = hot.rescan(WHOLE).expect("the edit is seen");
    assert!(!plan.restarts_runtime());
    assert_eq!(apply(&manager, WHOLE, &plan), Ok(()));
    assert!(manager.settle_extensions(WAIT));
    let icon = copied(data.path()).with_file_name("icon.png");
    assert_eq!(std::fs::read_to_string(icon).unwrap(), "second");
    manager.shutdown();
}
