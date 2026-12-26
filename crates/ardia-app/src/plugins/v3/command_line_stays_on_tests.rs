use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use ardia_engine::{BrowserEngine, EngineError, EngineEvent, MockBrowserEngine, ServiceEvent};
use parking_lot::Mutex;
use serde_json::{Value, json};

use crate::coordinator::{AppCoordinator, CoordinatorConfig};
use crate::plugins::official::CANCELLED;
use crate::plugins::official::test_archives::{Entry, file, gz, sha, tar};
use crate::plugins::programs::tests::program_file;
use crate::plugins::v3::CONTROL_PLUGIN;
use crate::plugins::v3::command_line_fixtures_tests::{
    CLI_URL, Shelf, cli_manifest, pinned, saved,
};
use crate::plugins::v3::grants::GrantBook;
use crate::plugins::v3::manager::Manager;
use crate::plugins::v3::programs_tests::{Bench, bench, idle_manager};

#[cfg_attr(unix, path = "command_line_client_unix.rs")]
#[cfg_attr(windows, path = "command_line_client_windows.rs")]
mod client;
#[path = "command_line_order_tests.rs"]
mod orders;
#[path = "command_line_restore_tests.rs"]
mod restores;

const VERSION: &str = "0.11.0";
const DEADLINE: &str = "The control server didn't start.";
const LISTEN: &str = "Couldn't listen on 127.0.0.1.";
const STOPPED: &str = "The control server stopped.";
const PUBLISH: &str = "Couldn't write ArdiaControl.json: No space left on device";
const POLICY: &str = "Remote debugging is turned off by your administrator.";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Starts,
    Refuses(&'static str),
    NoReply,
}

fn script(says: &str) -> String {
    if cfg!(windows) {
        format!("@echo {says}\r\n")
    } else {
        format!("#!/bin/sh\necho {says}\n")
    }
}

fn build(body: &str) -> Vec<u8> {
    build_at(VERSION, body)
}

fn build_at(version: &str, body: &str) -> Vec<u8> {
    let folder = |path| Entry {
        path,
        body: b"",
        mode: 0o755,
        kind: b'5',
    };
    gz(&tar(&[
        folder("cli/"),
        folder("cli/bin/"),
        file("cli/plugin.json", cli_manifest(version, "").as_bytes()),
        Entry {
            path: &format!("cli/bin/{}", program_file("ardia")),
            body: script(body).as_bytes(),
            mode: 0o755,
            kind: b'0',
        },
    ]))
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (kind, target) = (entry.file_type().unwrap(), to.join(entry.file_name()));
        if kind.is_dir() {
            copy_folder(&entry.path(), &target);
        } else if kind.is_symlink() {
            client::copy_link(&entry.path(), &target);
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
    std::fs::set_permissions(to, std::fs::metadata(from).unwrap().permissions()).unwrap();
}

struct Run {
    app: Arc<AppCoordinator>,
    engine: Arc<MockBrowserEngine>,
    asked: Arc<Mutex<Vec<bool>>>,
    generation: Arc<AtomicU64>,
}

struct Machine {
    name: &'static str,
    run: Option<Run>,
    bench: Bench,
    pinned_build: Vec<u8>,
    pinned_version: String,
    answer: Arc<Mutex<Answer>>,
    telemetry: Option<crate::telemetry::test_client::Started>,
    _scope: crate::control_scope::Entered,
}

impl Drop for Machine {
    fn drop(&mut self) {
        if let Some(run) = self.run.take() {
            run.app.begin_shutdown();
        }
    }
}

impl Machine {
    fn with_command_line_on(name: &'static str) -> Machine {
        let scope = crate::control_scope::ControlScope::isolated();
        let mut machine = Machine {
            name,
            run: None,
            bench: bench(),
            pinned_build: build("first"),
            pinned_version: VERSION.to_owned(),
            answer: Arc::new(Mutex::new(Answer::Starts)),
            telemetry: Some(crate::telemetry::test_client::start_isolated(true)),
            _scope: scope,
        };
        machine.launch();
        let archive = saved(&machine.bench, &machine.pinned_build);
        machine
            .bench
            .manager
            .install_official_archive(CONTROL_PLUGIN, &archive)
            .unwrap();
        machine.person_turns_it_on();
        machine.trace("the person turned it on");
        machine.assert_on("the person turned it on");
        machine
    }

    fn run(&self) -> &Run {
        self.run.as_ref().expect("Ardia is running")
    }

    fn launch_without_plugins(&mut self) {
        let (store, _) = ardia_state::BrowserStore::open(
            ardia_state::DataDir::new(&self.bench.data),
            Default::default(),
        )
        .unwrap();
        let engine = Arc::new(MockBrowserEngine::started());
        let asked: Arc<Mutex<Vec<bool>>> = Arc::default();
        let generation = Arc::new(AtomicU64::new(1));
        let (heard, starts, answer) = (asked.clone(), generation.clone(), self.answer.clone());
        engine.set_service_handler("ac_cli_control", move |_, args| {
            let on = args.get("on").and_then(Value::as_bool);
            heard.lock().extend(on);
            if on != Some(true) {
                return Ok(json!({
                    "state": "off", "connections": 0, "generation": starts.load(Ordering::SeqCst),
                }));
            }
            let generation = starts.fetch_add(1, Ordering::SeqCst) + 1;
            match *answer.lock() {
                Answer::Starts => {
                    Ok(json!({ "state": "on", "connections": 0, "generation": generation }))
                }
                Answer::Refuses(reason) => Ok(json!({
                    "state": "off", "connections": 0, "generation": generation, "reason": reason,
                })),
                Answer::NoReply => Err(EngineError::BadReply("not JSON".to_owned())),
            }
        });
        let shared: Arc<dyn BrowserEngine> = engine.clone();
        let app = AppCoordinator::new(
            Arc::new(store),
            shared,
            CoordinatorConfig {
                data_dir: Some(self.bench.data.clone()),
                scratch: true,
                ..CoordinatorConfig::default()
            },
        );
        app.set_waker(|| {});
        app.start();
        self.run = Some(Run {
            app,
            engine,
            asked,
            generation,
        });
        self.pump();
    }

    fn plugins_arrive(&mut self) {
        let app = self.run().app.clone();
        let manager = crate::plugins::v3::create(&app, &self.bench.data, true);
        manager.set_program_places(Ok(crate::plugins::v3::programs::v3_places(
            self.bench.scratch.places.clone(),
        )));
        *app.plugins_v3.lock() = Some(Arc::clone(&manager));
        self.bench.manager = manager;
        self.serve_pinned_build();
        self.bench.manager.start();
        self.pump();
    }

    fn launch(&mut self) {
        self.launch_without_plugins();
        self.plugins_arrive();
    }

    fn serve_pinned_build(&self) {
        let manager = &self.bench.manager;
        manager.set_official_catalog(vec![pinned(&self.pinned_build, &self.pinned_version)]);
        manager.set_official_transport(Some(Shelf::holding(&[(CLI_URL, &self.pinned_build)])));
    }

    fn quit(&mut self) {
        let run = self.run.take().expect("Ardia is running");
        let deadline = Instant::now() + Duration::from_secs(10);
        let watches = self.bench.manager.open_watches();
        run.app.begin_shutdown();
        assert!(run.app.store().save_and_close_by(deadline).succeeded);
        let _ = run.app.store().close_files_by(deadline);
        let bench = &mut self.bench;
        while !bench.manager.settled() {
            assert!(
                Instant::now() < deadline,
                "plugin work went on after Ardia quit"
            );
            std::thread::yield_now();
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        let watching = || watches.iter().any(|open| open.load(Ordering::Acquire) != 0);
        while bench.manager.reads_plugin_files() || watching() {
            assert!(
                Instant::now() < deadline,
                "the data folder is still in use after Ardia quit"
            );
            std::thread::yield_now();
        }
        bench.manager = idle_manager(&bench.scratch, &bench.data, &bench.config);
    }

    fn crash(&mut self) {
        assert!(self.run().app.store().flush(Duration::from_secs(10)));
        let as_killed = self.bench.scratch.root.join("as-killed");
        copy_folder(&self.bench.data, &as_killed);
        self.quit();
        self.set_data_aside();
        ardia_fs::placing::rename(&as_killed, &self.bench.data).unwrap();
    }

    fn set_data_aside(&self) {
        let aside = format!("aside-{}", uuid::Uuid::new_v4().simple());
        ardia_fs::placing::rename(&self.bench.data, &self.bench.scratch.root.join(aside)).unwrap();
    }

    fn pump(&self) {
        self.pump_main_thread();
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.bench.manager.settled() {
            assert!(Instant::now() < deadline, "the plugin work never settled");
            self.pump_main_thread();
            std::thread::yield_now();
        }
        self.pump_main_thread();
    }

    fn pump_main_thread(&self) {
        let app = &self.run().app;
        for _ in 0..64 {
            if app.pump().rounds == 0 && app.poll_parked() == 0 {
                break;
            }
        }
    }

    fn plugin_restarts(&self) {
        self.bench.manager.disable(CONTROL_PLUGIN);
        let _ = self.bench.manager.enable(CONTROL_PLUGIN);
        self.pump();
    }

    fn updated_while_running(&self, body: &str) -> bool {
        let manager = &self.bench.manager;
        let newer = build_at(&self.pinned_version, body);
        manager.set_official_catalog(vec![pinned(&newer, &self.pinned_version)]);
        manager.set_official_transport(Some(Shelf::holding(&[(CLI_URL, &newer)])));
        let outcomes = manager.update_officials_at_start();
        self.pump();
        outcomes.get(CONTROL_PLUGIN) == Some(&Ok(()))
    }

    fn update_in_settings(&self, body: &str) {
        let manager = &self.bench.manager;
        let newer = build_at(&self.pinned_version, body);
        manager.set_official_catalog(vec![pinned(&newer, &self.pinned_version)]);
        let shelf = Shelf::holding(&[(CLI_URL, &newer)]);
        manager
            .deliver_official(CONTROL_PLUGIN, shelf.as_ref())
            .unwrap()
            .expect("a newer copy was installed");
        self.pump();
    }

    fn change_another_setting(&self) {
        let app = &self.run().app;
        let shown = app.store().snapshot().settings.show_cli_pill;
        app.dispatch_action(ardia_state::Action::UpdateSettings {
            patch: ardia_state::settings::SettingsPatch::new().set("showCliPill", !shown),
            from_sync: false,
        })
        .unwrap();
        self.pump();
    }

    fn change_while_the_engine_answers(&mut self, change: impl FnOnce(&Machine)) {
        self.quit();
        self.launch_without_plugins();
        let engine = self.run().engine.clone();
        engine.gate().hold_services(&["ac_cli_control"]);
        self.plugins_arrive();
        change(self);
        self.pump();
        engine.gate().stop_holding();
        engine.gate().release_all();
        self.pump();
    }

    fn person_turns_it_on(&self) {
        let host: &dyn ardia_ui::UiHost = self.run().app.as_ref();
        let reviewed = host.plugin_detail(CONTROL_PLUGIN).unwrap().access_hash;
        host.turn_plugin_on(CONTROL_PLUGIN.into(), reviewed);
        self.pump();
    }

    fn engine_says(&self, state: &str, connections: u32, reason: Option<&str>) {
        let run = self.run();
        let mut payload = json!({
            "state": state,
            "connections": connections,
            "generation": run.generation.load(Ordering::SeqCst),
        });
        if let Some(reason) = reason {
            payload["reason"] = json!(reason);
        }
        run.engine.emit(EngineEvent::Service(ServiceEvent {
            topic: "cliControl".to_owned(),
            profile: None,
            off_the_record: false,
            payload,
        }));
        self.pump();
    }

    fn setting_on(&self) -> bool {
        self.run().app.store().snapshot().settings.cli_control
    }

    fn installed_build(&self) -> String {
        crate::plugins::v3::official::read_receipts(&self.bench.data)[CONTROL_PLUGIN]
            .sha256
            .clone()
    }

    fn trace(&self, step: &str) -> String {
        let run = self.run();
        let state = run.app.store().snapshot();
        let has = |keys: &[String]| keys.iter().any(|key| key == "cliControl");
        let running = self.bench.manager.running(CONTROL_PLUGIN);
        let book = GrantBook::load(&self.bench.data);
        let grant = book.get(CONTROL_PLUGIN).map(|grant| {
            let same = running
                .as_ref()
                .map(|ctx| ctx.manifest.capability_hash() == grant.approved);
            format!("enabled={} matches_running={same:?}", grant.is_enabled())
        });
        let counts: Vec<String> =
            ardia_telemetry::counts::take(crate::counted::current_period().as_ref())
                .iter()
                .filter(|(key, count)| {
                    (key.starts_with("cli_control") || key.starts_with("plugin_v3_official"))
                        && count.as_u64() != Some(0)
                })
                .map(|(key, count)| format!("{key}={count}"))
                .collect();
        let line = format!(
            "[{}] {step}: cliControl={} chosen={} inferred={} chosen_here={} grant=({}) running={} asked={:?} counters={counts:?}",
            self.name,
            state.settings.cli_control,
            has(&state.settings_meta.chosen),
            has(&state.settings_meta.inferred),
            state.settings_meta.chosen_here("cliControl"),
            grant.unwrap_or_else(|| "none".to_owned()),
            running.is_some(),
            run.asked.lock(),
        );
        eprintln!("{line}");
        line
    }

    fn assert_on(&self, step: &str) {
        let line = self.trace(step);
        assert!(self.setting_on(), "the setting is off. {line}");
        assert!(
            self.bench.manager.is_running(CONTROL_PLUGIN),
            "the plugin isn't running. {line}"
        );
        assert_eq!(
            self.run().asked.lock().last(),
            Some(&true),
            "the engine's server wasn't left on. {line}"
        );
    }
}

fn a_failed_launch_then_a_good_one(name: &'static str, failure: Answer) {
    let mut machine = Machine::with_command_line_on(name);
    machine.quit();
    *machine.answer.lock() = failure;
    machine.launch();
    machine.trace("launched while the control server fails");
    *machine.answer.lock() = Answer::Starts;
    machine.quit();
    machine.launch();
    machine.assert_on("launched again with a working control server");
}

#[test]
fn a_rebuilt_plugin_with_the_same_version_stays_on_after_a_restart() {
    let mut machine = Machine::with_command_line_on("same version, restart");
    machine.quit();
    machine.pinned_build = build("rebuilt");
    machine.launch();
    assert_eq!(machine.installed_build(), sha(&machine.pinned_build));
    machine.assert_on("launched with the rebuilt plugin");
    machine.quit();
    machine.launch();
    machine.assert_on("launched once more");
}

#[test]
fn quitting_during_a_removal_never_leaves_control_on_without_the_plugin() {
    let mut machine = Machine::with_command_line_on("removal-at-quit");
    let remove = |machine: &Machine| {
        let manager = &machine.bench.manager;
        let identity = manager.removal_identity(CONTROL_PLUGIN).unwrap();
        let removing = manager.remove_in_background(CONTROL_PLUGIN, &identity);
        futures::executor::block_on(removing).unwrap().removed
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let store = machine.run().app.store().clone();
    assert!(store.save_and_close_by(deadline).succeeded);
    assert!(
        !remove(&machine),
        "nothing is removed once \"off\" can't be saved any more"
    );
    machine.quit();
    machine.launch();
    assert!(machine.setting_on());
    assert!(machine.bench.manager.owns_official(CONTROL_PLUGIN));

    assert!(remove(&machine));
    let session = std::fs::read(machine.bench.data.join("session.json")).unwrap();
    let session: Value = serde_json::from_slice(&session).unwrap();
    assert_eq!(
        session["settings"]["cliControl"], false,
        "off is on the disk before anyone hears of the removal"
    );
    machine.quit();
    machine.launch();
    assert!(!machine.setting_on(), "off is saved with the removal");
}

#[test]
fn a_rebuilt_plugin_with_the_same_version_stays_on_after_a_crash() {
    let mut machine = Machine::with_command_line_on("same version, crash");
    machine.crash();
    machine.pinned_build = build("rebuilt");
    machine.launch();
    assert_eq!(machine.installed_build(), sha(&machine.pinned_build));
    machine.assert_on("launched after the crash with the rebuilt plugin");
    machine.crash();
    machine.launch();
    machine.assert_on("launched after a second crash");
}

#[test]
fn replacing_the_plugin_under_a_connected_command_never_stops_control() {
    let mut machine = Machine::with_command_line_on("replaced while connected");
    let folder = client::private_folder();
    let socket = folder.path().join("control.sock");
    machine
        .run()
        .app
        .configure_control_socket(folder.path().to_owned(), Some(socket.clone()));
    let mut client = client::Client::connect(&socket);
    machine.engine_says("on", 1, None);
    let asked_before = machine.run().asked.lock().len();
    machine.pinned_build = build("rebuilt");
    machine.serve_pinned_build();
    let outcomes = machine.bench.manager.update_officials_at_start();
    assert_eq!(outcomes.get(CONTROL_PLUGIN), Some(&Ok(())));
    machine.pump();
    assert_eq!(machine.installed_build(), sha(&machine.pinned_build));
    machine.assert_on("replaced while a command was connected");
    assert!(
        !machine.run().asked.lock()[asked_before..].contains(&false),
        "the swap told the engine to stop, which deletes ArdiaControl.json"
    );
    assert!(
        client.still_connected(),
        "the connection ended with the swap"
    );
    machine.quit();
    machine.launch();
    machine.assert_on("launched after the swap");
}

fn update_while_read(
    machine: &mut Machine,
    newer: Vec<u8>,
    while_it_waits: impl FnOnce(&Manager),
) -> Result<(), String> {
    let manager = Arc::clone(&machine.bench.manager);
    let before = machine.installed_build();
    machine.pinned_build = newer;
    machine.serve_pinned_build();
    let waited = manager.folders().waited();
    let updating = manager.folders().read(|| {
        let updater = Arc::clone(&manager);
        let updating = std::thread::spawn(move || updater.update_officials_at_start());
        let started = Instant::now();
        while manager.folders().waited() == waited
            && machine.installed_build() == before
            && !updating.is_finished()
        {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the update waits for a read without asking for its turn"
            );
            std::thread::yield_now();
        }
        assert_eq!(machine.installed_build(), before, "replaced while read");
        assert!(manager.is_running(CONTROL_PLUGIN), "stopped while it waits");
        while_it_waits(&manager);
        updating
    });
    let updater = updating.thread().id();
    let mut outcomes = updating.join().unwrap();
    assert!(
        !manager.folders().read_by(updater),
        "the update waits for others to read before it ends"
    );
    outcomes.remove(CONTROL_PLUGIN).expect("an update was due")
}

fn offers_an_update(manager: &Manager) -> bool {
    let shown = manager.official_plugins();
    let shown = shown.iter().find(|plugin| plugin.name == CONTROL_PLUGIN);
    shown.expect("Command Line is listed").update.is_some()
}

#[test]
fn an_update_waits_while_the_plugins_folder_is_read() {
    let mut machine = Machine::with_command_line_on("updated while read");
    let updated = update_while_read(&mut machine, build("rebuilt"), |_| {});
    assert_eq!(updated, Ok(()));
    assert!(!offers_an_update(&machine.bench.manager));
    machine.pump();
    assert_eq!(machine.installed_build(), sha(&machine.pinned_build));
}

#[test]
fn an_update_that_cant_be_unpacked_leaves_the_earlier_copy() {
    let mut machine = Machine::with_command_line_on("damaged while read");
    let before = machine.installed_build();
    let damaged = update_while_read(&mut machine, gz(b"no archive"), |_| {});
    assert!(damaged.is_err());
    machine.pump();
    assert_eq!(machine.installed_build(), before);
    machine.assert_on("its update couldn't be unpacked");
}

#[test]
fn an_update_skipped_while_it_waits_for_a_read_leaves_the_earlier_copy() {
    let mut machine = Machine::with_command_line_on("skipped while read");
    let before = machine.installed_build();
    let skipped = update_while_read(&mut machine, build("rebuilt"), |manager| {
        assert!(manager.cancel_official_install(CONTROL_PLUGIN));
    });
    assert_eq!(skipped, Err(CANCELLED.to_owned()));
    machine.pump();
    assert_eq!(machine.installed_build(), before);
    machine.assert_on("skipped while it waited");
    let root = machine.bench.manager.official_root();
    let left = std::fs::read_dir(root).unwrap().flatten();
    let names = left.map(|entry| entry.file_name().to_string_lossy().into_owned());
    let staged: Vec<_> = names.filter(|name| name.contains(".staging-")).collect();
    assert!(staged.is_empty(), "left behind: {staged:?}");
}

#[test]
fn a_missed_start_deadline_is_forgotten_at_the_next_launch() {
    a_failed_launch_then_a_good_one("deadline", Answer::Refuses(DEADLINE));
}

#[test]
fn a_port_that_could_not_be_opened_is_forgotten_at_the_next_launch() {
    a_failed_launch_then_a_good_one("listen", Answer::Refuses(LISTEN));
}

#[test]
fn a_control_file_that_could_not_be_written_is_forgotten_at_the_next_launch() {
    a_failed_launch_then_a_good_one("publish", Answer::Refuses(PUBLISH));
}

#[test]
fn an_engine_that_did_not_answer_is_forgotten_at_the_next_launch() {
    a_failed_launch_then_a_good_one("no answer", Answer::NoReply);
}

#[test]
fn a_control_server_that_stopped_hours_later_is_forgotten_at_the_next_launch() {
    let mut machine = Machine::with_command_line_on("stopped");
    machine.engine_says("off", 0, Some(STOPPED));
    machine.trace("the control server stopped");
    machine.quit();
    machine.launch();
    machine.assert_on("launched again after the server had stopped");
}

#[test]
fn an_administrators_off_is_refused_at_every_launch_and_ends_with_the_policy() {
    let mut machine = Machine::with_command_line_on("policy");
    *machine.answer.lock() = Answer::Refuses(POLICY);
    for step in ["the first managed launch", "the second managed launch"] {
        machine.quit();
        machine.launch();
        machine.trace(step);
        assert!(
            !machine.run().app.program_control_on(),
            "{step}: a refused server left control on"
        );
    }
    *machine.answer.lock() = Answer::Starts;
    machine.quit();
    machine.launch();
    machine.assert_on("launched after the policy ended");
}

#[test]
fn a_failure_before_the_plugins_arrive_is_forgotten_at_the_next_launch() {
    let mut machine = Machine::with_command_line_on("failure, plugins never arrive");
    machine.quit();
    *machine.answer.lock() = Answer::Refuses(LISTEN);
    machine.launch_without_plugins();
    machine.trace("the server failed and the plugins never arrived");
    *machine.answer.lock() = Answer::Starts;
    machine.quit();
    machine.launch();
    machine.assert_on("launched again with plugins");
}

#[test]
fn a_launch_where_the_plugins_never_arrive_keeps_the_saved_on() {
    let mut machine = Machine::with_command_line_on("plugins never arrive");
    machine.quit();
    machine.launch_without_plugins();
    machine.trace("the plugins never arrived");
    assert!(machine.setting_on());
    machine.quit();
    machine.launch();
    machine.assert_on("launched again with plugins");
}

#[test]
fn a_persons_stop_survives_restarts_a_crash_and_a_rebuilt_plugin() {
    let mut machine = Machine::with_command_line_on("the person's Stop");
    machine.run().app.stop_program_control_now();
    machine.pump();
    for rebuilt in ["first", "rebuilt", "rebuilt again"] {
        machine.crash();
        machine.pinned_build = build(rebuilt);
        machine.launch();
        machine.trace("launched after Stop");
        assert!(!machine.setting_on(), "{rebuilt}: Stop was undone");
        machine.quit();
        machine.launch();
        assert!(!machine.setting_on(), "{rebuilt}: Stop was undone later");
    }
}
