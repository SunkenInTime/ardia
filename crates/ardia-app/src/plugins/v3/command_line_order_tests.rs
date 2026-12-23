use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;

use super::*;
use crate::plugins::v3::manager::upgrade::{read_marker, write_marker};

#[derive(Clone, Copy, Debug)]
enum Step {
    Restart,
    Crash,
    AppUpdate,
    PluginUpdate,
    SameVersionReinstall,
    PluginsArriveLate,
    PluginsNeverArrive,
    FailsWhileRunning,
    StopsWhileRunning,
    FailsAtLaunch,
    PersonTurnsItOn,
    PersonTurnsItOff,
    PersonPressesStop,
    PersonRemovesAndReinstalls,
    PersonStopsItWhileRestoring,
    PluginStopsWhileRestoring,
    PluginUpdatesWhileRestoring,
    ServerTakenThenSettingWhileRestoring,
    ServerTakenThenUpdateWhileRestoring,
    NoAnswerWhileRestoring,
    NoAnswerThenPluginRestarts,
    NoAnswerThenPluginUpdates,
    ServerTakenThenPluginRestarts,
    ServerTakenThenPluginUpdates,
}

const STEPS: [Step; 24] = [
    Step::Restart,
    Step::Crash,
    Step::AppUpdate,
    Step::PluginUpdate,
    Step::SameVersionReinstall,
    Step::PluginsArriveLate,
    Step::PluginsNeverArrive,
    Step::FailsWhileRunning,
    Step::StopsWhileRunning,
    Step::FailsAtLaunch,
    Step::PersonTurnsItOn,
    Step::PersonTurnsItOff,
    Step::PersonPressesStop,
    Step::PersonRemovesAndReinstalls,
    Step::PersonStopsItWhileRestoring,
    Step::PluginStopsWhileRestoring,
    Step::PluginUpdatesWhileRestoring,
    Step::ServerTakenThenSettingWhileRestoring,
    Step::ServerTakenThenUpdateWhileRestoring,
    Step::NoAnswerWhileRestoring,
    Step::NoAnswerThenPluginRestarts,
    Step::NoAnswerThenPluginUpdates,
    Step::ServerTakenThenPluginRestarts,
    Step::ServerTakenThenPluginUpdates,
];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Saved {
    person_wants_it: bool,
    marks: Vec<&'static str>,
}

impl Saved {
    fn has(&self, mark: &str) -> bool {
        self.marks.contains(&mark)
    }
}

struct Folder {
    data: PathBuf,
    build: Vec<u8>,
    version: String,
    path: Vec<Step>,
}

impl Machine {
    fn next_build(&mut self, builds: &mut u32, same_version: bool) {
        *builds += 1;
        if !same_version {
            self.pinned_version = format!("0.12.{builds}");
        }
        self.pinned_build = build_at(&self.pinned_version, &format!("build {builds}"));
    }

    fn remove_and_reinstall(&self) {
        let app = &self.run().app;
        let manager = &self.bench.manager;
        manager.uninstall_official(CONTROL_PLUGIN).unwrap();
        let request = app.control_install_request();
        let archive = saved(&self.bench, &self.pinned_build);
        manager
            .install_official_archive(CONTROL_PLUGIN, &archive)
            .unwrap();
        assert!(manager.turn_on_installed_official(CONTROL_PLUGIN, None));
        app.stop_program_control_now();
        if let Some(request) = request {
            app.enable_control_after_install(request);
        }
        self.pump();
    }

    fn take(&mut self, step: Step, builds: &mut u32) {
        match step {
            Step::Restart => {}
            Step::Crash => {
                self.crash();
                self.launch();
            }
            Step::AppUpdate => {
                self.quit();
                let mut marker = read_marker(&self.bench.data);
                marker.plugins_current_for = "0.0.1".to_owned();
                write_marker(&self.bench.data, &marker).unwrap();
                self.next_build(builds, false);
                self.launch();
            }
            Step::PluginUpdate | Step::SameVersionReinstall => {
                self.quit();
                self.next_build(builds, matches!(step, Step::SameVersionReinstall));
                self.launch();
            }
            Step::PluginsArriveLate => {
                self.quit();
                self.launch_without_plugins();
                self.engine_says("on", 0, None);
                self.plugins_arrive();
            }
            Step::PluginsNeverArrive => {
                self.quit();
                self.launch_without_plugins();
            }
            Step::FailsWhileRunning => self.engine_says("off", 0, Some(PUBLISH)),
            Step::StopsWhileRunning => self.engine_says("off", 0, Some(STOPPED)),
            Step::FailsAtLaunch => {
                self.quit();
                *self.answer.lock() = Answer::Refuses(DEADLINE);
                self.launch();
                *self.answer.lock() = Answer::Starts;
            }
            Step::PersonTurnsItOn => self.person_turns_it_on(),
            Step::PersonTurnsItOff => {
                let host: &dyn ardia_ui::UiHost = self.run().app.as_ref();
                host.turn_plugin_off(CONTROL_PLUGIN.into());
                self.pump();
            }
            Step::PersonPressesStop => {
                self.run().app.stop_program_control_now();
                self.pump();
            }
            Step::PersonRemovesAndReinstalls => self.remove_and_reinstall(),
            Step::PersonStopsItWhileRestoring
            | Step::PluginStopsWhileRestoring
            | Step::PluginUpdatesWhileRestoring
            | Step::ServerTakenThenSettingWhileRestoring
            | Step::ServerTakenThenUpdateWhileRestoring => {
                *builds += 1;
                let newer = format!("swapped {builds}");
                self.engine_says("off", 0, Some(PUBLISH));
                self.change_while_the_engine_answers(|machine| match step {
                    Step::PersonStopsItWhileRestoring => {
                        machine.run().app.stop_program_control_now()
                    }
                    Step::PluginStopsWhileRestoring => {
                        machine.bench.manager.disable(CONTROL_PLUGIN);
                    }
                    Step::PluginUpdatesWhileRestoring => {
                        machine.update_must_arrive(&newer);
                    }
                    Step::ServerTakenThenSettingWhileRestoring => {
                        machine.engine_says("off", 0, Some(STOPPED));
                        machine.change_another_setting();
                    }
                    _ => {
                        machine.engine_says("off", 0, Some(STOPPED));
                        machine.update_must_arrive(&newer);
                    }
                });
            }
            Step::NoAnswerThenPluginRestarts
            | Step::NoAnswerThenPluginUpdates
            | Step::ServerTakenThenPluginRestarts
            | Step::ServerTakenThenPluginUpdates => {
                *builds += 1;
                let newer = format!("swapped {builds}");
                self.engine_says("off", 0, Some(PUBLISH));
                self.quit();
                *self.answer.lock() = match step {
                    Step::NoAnswerThenPluginRestarts | Step::NoAnswerThenPluginUpdates => {
                        Answer::NoReply
                    }
                    _ => Answer::Refuses(STOPPED),
                };
                self.launch();
                *self.answer.lock() = Answer::Starts;
                match step {
                    Step::NoAnswerThenPluginRestarts | Step::ServerTakenThenPluginRestarts => {
                        self.plugin_restarts();
                    }
                    _ => {
                        self.update_must_arrive(&newer);
                    }
                }
            }
            Step::NoAnswerWhileRestoring => {
                self.engine_says("off", 0, Some(PUBLISH));
                self.quit();
                *self.answer.lock() = Answer::NoReply;
                self.launch();
                self.engine_says("on", 0, None);
                *self.answer.lock() = Answer::Starts;
            }
        }
    }

    fn update_must_arrive(&self, newer: &str) {
        let approved = self.saved_state(false).has("approved");
        let updated = self.updated_while_running(newer);
        assert!(
            updated || !approved,
            "the approved plugin wasn't updated to {newer}"
        );
    }

    fn saved_state(&self, person_wants_it: bool) -> Saved {
        let state = self.run().app.store().snapshot();
        let has = |keys: &[String]| keys.iter().any(|key| key == "cliControl");
        let approved = GrantBook::load(&self.bench.data)
            .get(CONTROL_PLUGIN)
            .is_some_and(|grant| grant.is_enabled());
        let marks = [
            ("on", state.settings.cli_control),
            ("chosen", has(&state.settings_meta.chosen)),
            ("inferred", has(&state.settings_meta.inferred)),
            ("approved", approved),
        ];
        Saved {
            person_wants_it,
            marks: marks
                .into_iter()
                .filter_map(|(mark, set)| set.then_some(mark))
                .collect(),
        }
    }

    fn keep(&self, states: usize, path: Vec<Step>) -> Folder {
        let data = self.bench.scratch.root.join(format!("state-{states}"));
        copy_folder(&self.bench.data, &data);
        Folder {
            data,
            build: self.pinned_build.clone(),
            version: self.pinned_version.clone(),
            path,
        }
    }

    fn launch_from(&mut self, folder: &Folder) {
        self.set_data_aside();
        copy_folder(&folder.data, &self.bench.data);
        self.pinned_build = folder.build.clone();
        self.pinned_version = folder.version.clone();
        self.launch();
    }
}

fn wants_after(step: Step, wanted: bool) -> bool {
    match step {
        Step::PersonTurnsItOn => true,
        Step::PersonTurnsItOff
        | Step::PersonPressesStop
        | Step::PersonRemovesAndReinstalls
        | Step::PersonStopsItWhileRestoring => false,
        _ => wanted,
    }
}

fn may_be_off_until_the_next_launch(step: Step) -> bool {
    matches!(
        step,
        Step::FailsWhileRunning
            | Step::StopsWhileRunning
            | Step::FailsAtLaunch
            | Step::PluginStopsWhileRestoring
    ) || must_be_off_until_the_next_launch(step)
}

fn must_be_off_until_the_next_launch(step: Step) -> bool {
    matches!(
        step,
        Step::ServerTakenThenSettingWhileRestoring
            | Step::ServerTakenThenUpdateWhileRestoring
            | Step::NoAnswerWhileRestoring
            | Step::NoAnswerThenPluginRestarts
            | Step::NoAnswerThenPluginUpdates
            | Step::ServerTakenThenPluginRestarts
            | Step::ServerTakenThenPluginUpdates
    )
}

#[test]
fn after_every_order_of_steps_the_next_launch_follows_the_persons_last_choice() {
    let mut machine = Machine::with_command_line_on("every order");
    machine.telemetry = None;
    let mut builds = 0;
    let first = machine.saved_state(true);
    machine.quit();
    let mut folders = BTreeMap::from([(first.clone(), machine.keep(0, Vec::new()))]);
    let mut waiting = VecDeque::from([first]);
    let mut walked = 0;
    let mut wrong = Vec::new();
    while let Some(from) = waiting.pop_front() {
        for step in STEPS {
            let folder = &folders[&from];
            let mut path = folder.path.clone();
            machine.launch_from(folder);
            if machine.setting_on() != from.person_wants_it {
                wrong.push(format!("launched after {path:?}: {from:?}"));
                machine.quit();
                break;
            }
            machine.take(step, &mut builds);
            path.push(step);
            let wanted = wants_after(step, from.person_wants_it);
            let on = machine.setting_on();
            let wrongly_on = on && (!wanted || must_be_off_until_the_next_launch(step));
            let wrongly_off = !on && wanted && !may_be_off_until_the_next_launch(step);
            if wrongly_on || wrongly_off {
                wrong.push(format!("{path:?}: on={on}, the person wants {wanted}"));
            }
            let state = machine.saved_state(wanted);
            machine.quit();
            walked += 1;
            if !folders.contains_key(&state) {
                let kept = machine.keep(folders.len(), path);
                folders.insert(state.clone(), kept);
                waiting.push_back(state);
            }
        }
    }
    eprintln!(
        "walked {walked} steps from {} saved states: {:?}",
        folders.len(),
        folders.keys().collect::<Vec<_>>()
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(
        folders
            .keys()
            .any(|state| state.has("inferred") && !state.has("on")),
        "the walk never saved an engine failure"
    );
    assert!(folders.keys().any(|state| !state.person_wants_it));
}
