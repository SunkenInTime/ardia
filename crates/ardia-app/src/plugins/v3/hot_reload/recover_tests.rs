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
    let dir = manager.official_root().join(WHOLE);
    std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
    std::fs::rename(whole_plugin(data), &dir).unwrap();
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
