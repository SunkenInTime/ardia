use std::collections::BTreeSet;

use ardia_engine::mock::MockCall;
use ardia_engine::mock_gate::HeldKind;
use ardia_engine::{BrowserEngine as _, EngineError};
use ardia_state::actions::Action;
use ardia_state::closed::{can_undo_clear, cleared_histories_of, recently_closed_to_clear};
use ardia_state::{BrowserState, ProfileId, TabId};
use serde_json::json;

use crate::tab_lifecycle::tests::World;

fn named(world: &World) -> Vec<String> {
    let calls = world.engine.calls().into_iter();
    calls
        .filter_map(|call| match call {
            MockCall::Service { name, args, .. } if name == "ac_tab_restore_forget_keys" => {
                serde_json::from_value::<Vec<String>>(args["keys"].clone()).ok()
            }
            _ => None,
        })
        .flatten()
        .collect()
}

fn release(world: &World, wanted: impl Fn(&HeldKind) -> bool) -> usize {
    let gate = world.engine.gate();
    let held = gate.held().into_iter().filter(|held| wanted(&held.kind));
    held.filter(|held| gate.release(held.id)).count()
}

fn opens_a_profile(kind: &HeldKind) -> bool {
    matches!(kind, HeldKind::LoadProfile { .. })
}

fn world_on_disk(hidden: usize) -> (World, tempfile::TempDir) {
    let world = World::new(hidden);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Default")).unwrap();
    world.engine.set_profile_root(dir.path().to_string_lossy());
    world.app.bridge.lock().profile_paths.clear();
    world
        .engine
        .set_service_handler("ac_tab_restore_forget_keys", |_, _| {
            Ok(json!({ "tabs": 1 }))
        });
    (world, dir)
}

#[test]
fn a_profile_opened_for_a_clear_is_left_to_the_idle_sweep_even_when_it_cannot_be_read() {
    for (readable, opened_meanwhile) in [(true, false), (false, false), (true, true), (false, true)]
    {
        let (world, dir) = world_on_disk(0);
        let (app, engine) = (&world.app, &world.engine);
        let made = app.dispatch_action(Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        });
        let work = made.unwrap().profile.unwrap();
        let state = app.store().snapshot();
        let folder = crate::reconcile::canonical_profile_folder(&state, &work);
        std::fs::create_dir_all(dir.path().join(&folder)).unwrap();
        let id = futures::executor::block_on(engine.load_profile(&folder)).unwrap();
        engine.gate().hold(opens_a_profile);
        app.forget_closed_histories(vec![(work.clone(), "closed".into())]);
        if !readable {
            engine.fail_profile_info(id, Some(EngineError::NotStarted));
        }
        if opened_meanwhile {
            app.bridge.lock().profiles.insert(work, id);
        }
        assert_eq!(release(&world, opens_a_profile), 1);
        app.poll_parked();
        let case = format!("readable {readable}, opened meanwhile {opened_meanwhile}");
        let left = app
            .bridge
            .lock()
            .lifecycle
            .profiles
            .orphaned
            .get(&folder)
            .copied();
        assert_eq!(left, (!opened_meanwhile).then_some(id), "{case}");
        assert_eq!(named(&world).len(), usize::from(readable), "{case}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    CloseTab,
    ClearUnpinned,
    ClosePin,
    OpenPin,
    ClearTheList,
    Undo,
    Reopen,
    ProfileOpens,
    HistoryArrives,
    Quit,
}

const STEPS: [Step; 10] = [
    Step::CloseTab,
    Step::ClearUnpinned,
    Step::ClosePin,
    Step::OpenPin,
    Step::ClearTheList,
    Step::Undo,
    Step::Reopen,
    Step::ProfileOpens,
    Step::HistoryArrives,
    Step::Quit,
];
const LONGEST: u32 = 4;
const SEQUENCES: usize = 22_220;

fn waited_for(state: &BrowserState) -> BTreeSet<String> {
    let waiting = state.tabs.values().filter_map(|t| t.page.pending_restore());
    waiting.map(str::to_owned).collect()
}

fn needed(state: &BrowserState) -> BTreeSet<String> {
    let rows = state.closed.tabs.iter().chain(state.closed.all_cleaned());
    let undos = state.cleared.iter();
    let working = undos.filter(|(window, _)| can_undo_clear(state, window));
    let undoable = working.flat_map(|(_, undo)| &undo.entries);
    rows.chain(undoable)
        .flat_map(|row| {
            [
                row.tab_id.as_ref().map(TabId::to_string),
                row.restore_from.clone(),
            ]
        })
        .flatten()
        .chain(waited_for(state))
        .collect()
}

struct Run {
    world: World,
    asleep: bool,
    pin: TabId,
    path: Vec<Step>,
    named_before: usize,
    left: BTreeSet<String>,
    closed: BTreeSet<String>,
    excused: BTreeSet<String>,
    broken: Vec<String>,
    _dir: tempfile::TempDir,
}

impl Run {
    fn new(asleep: bool) -> Self {
        let (world, dir) = world_on_disk(2);
        let engine = &world.engine;
        engine.set_service_handler("ac_tab_restore_forget", |_, _| Ok(json!({})));
        engine.set_service_handler("ac_tab_restore_take", |_, _| {
            Ok(json!({ "state": r#"["https://before.example/","https://again.example/"]"#, "entry": 41 }))
        });
        engine.gate().hold(|kind| {
            opens_a_profile(kind) || kind.service_name() == Some("ac_tab_restore_take")
        });
        let pin = world.hidden[1].clone();
        world.app.dispatch_quietly(Action::SetPin {
            tab: pin.clone(),
            pin: Some(ardia_state::model::TabPin::Row),
        });
        for tab in &world.hidden {
            world.app.dispatch_quietly(Action::CloseTabs {
                tabs: vec![tab.clone()],
                last_closes_window: false,
            });
            world.pump();
        }
        let left = BTreeSet::from([world.hidden[0].to_string()]);
        let closed = BTreeSet::from([left.first().unwrap().clone(), pin.to_string()]);
        Run {
            world,
            asleep,
            pin,
            path: Vec::new(),
            named_before: 0,
            left,
            closed,
            excused: BTreeSet::new(),
            broken: Vec::new(),
            _dir: dir,
        }
    }

    fn held(&self, wanted: impl Fn(&HeldKind) -> bool) -> usize {
        let held = self.world.engine.gate().held();
        held.iter().filter(|held| wanted(&held.kind)).count()
    }

    fn loose_tabs(&self) -> Vec<TabId> {
        let state = self.world.app.store().snapshot();
        let listed = state.windows[&state.window_order[0]].tab_ids.iter();
        listed.filter(|id| **id != self.pin).cloned().collect()
    }

    fn is_possible(&self, step: Step) -> bool {
        let state = self.world.app.store().snapshot();
        let window = &state.window_order[0];
        let pin_has_a_page = state.tabs[&self.pin].page.has_page();
        let quitting = self.world.app.is_shutting_down();
        match step {
            Step::CloseTab => self.loose_tabs().len() > 1,
            Step::ClosePin => pin_has_a_page,
            Step::OpenPin => !pin_has_a_page,
            Step::ClearUnpinned => true,
            Step::ClearTheList | Step::Reopen => !recently_closed_to_clear(&state, None).is_empty(),
            Step::Undo => state.cleared.contains_key(window),
            Step::ProfileOpens => self.held(opens_a_profile) > 0,
            Step::HistoryArrives => self.held(|kind| !opens_a_profile(kind)) > 0,
            Step::Quit => !quitting,
        }
    }

    fn settle(&self) {
        for _ in 0..3 {
            self.world.app.poll_parked();
            self.world.pump();
        }
    }

    fn clear_the_list(&mut self) {
        let app = &self.world.app;
        let opening = self.held(opens_a_profile);
        let profile = ProfileId::default_profile();
        let clear = Action::ClearRecentlyClosed { window: None };
        if !self.asleep {
            app.dispatch_action(clear).expect("a clear");
            assert_eq!(self.held(opens_a_profile), opening, "{:?}", self.path);
            return;
        }
        let id = app.bridge.lock().profiles.engine_of(&profile);
        let id = id.expect("the profile's engine id");
        app.bridge.lock().profiles.forget(&profile);
        app.dispatch_action(clear).expect("a clear");
        app.bridge.lock().profiles.insert(profile, id);
        let quitting = app.is_shutting_down();
        let most = opening + usize::from(!quitting);
        assert!(self.held(opens_a_profile) <= most, "{:?}", self.path);
        if quitting {
            let needed = needed(&app.store().snapshot());
            self.excused.extend(self.left.difference(&needed).cloned());
        }
    }

    fn take(&mut self, step: Step) {
        self.path.push(step);
        let app = &self.world.app;
        let state = app.store().snapshot();
        let window = state.window_order[0].clone();
        match step {
            Step::CloseTab | Step::ClosePin => {
                let tab = match step {
                    Step::CloseTab => self.loose_tabs()[0].clone(),
                    _ => self.pin.clone(),
                };
                app.dispatch_quietly(Action::CloseTabs {
                    tabs: vec![tab],
                    last_closes_window: false,
                });
            }
            Step::OpenPin => {
                let tab = self.pin.clone();
                app.dispatch_quietly(Action::ActivateTab { tab });
            }
            Step::ClearUnpinned => {
                app.dispatch_quietly(Action::ClearUnpinned { window });
            }
            Step::ClearTheList => self.clear_the_list(),
            Step::Undo => {
                app.dispatch_quietly(Action::UndoClear { window });
            }
            Step::Reopen => {
                app.dispatch_quietly(Action::ReopenClosed {
                    window: Some(window),
                });
            }
            Step::ProfileOpens => {
                assert!(release(&self.world, opens_a_profile) > 0);
            }
            Step::HistoryArrives => {
                assert!(release(&self.world, |kind| !opens_a_profile(kind)) > 0);
            }
            Step::Quit => app.quit_now(),
        }
        self.settle();
        let after = self.world.app.store().snapshot();
        if step == Step::HistoryArrives {
            for key in waited_for(&state).difference(&waited_for(&after)) {
                self.left.remove(key);
            }
        }
        if matches!(step, Step::CloseTab | Step::ClearUnpinned) {
            let ended = state
                .tabs
                .values()
                .filter(|t| after.tab(t.id.as_str()).is_none());
            for tab in ended.filter(|tab| !tab.url.is_empty()) {
                let history = tab.history_key().to_string();
                self.closed.extend([tab.id.to_string(), history.clone()]);
                self.left.insert(history);
            }
        }
        self.check();
    }

    fn check(&mut self) {
        let state = self.world.app.store().snapshot();
        let needed = needed(&state);
        let named = named(&self.world);
        for (at, key) in named.iter().enumerate() {
            let used_again_since = at < self.named_before && *key == self.pin.to_string();
            if used_again_since {
                continue;
            }
            let has_a_page = state.tab(key).is_some_and(|tab| tab.page.has_page());
            let wrong = [
                (needed.contains(key), "is needed"),
                (has_a_page, "is open"),
                (!self.closed.contains(key), "was never closed"),
            ];
            for (_, what) in wrong.into_iter().filter(|(happened, _)| *happened) {
                self.broken
                    .push(format!("{:?}: {key} went and {what}", self.path));
            }
        }
        self.named_before = named.len();
    }

    fn finish(mut self) -> (usize, Vec<String>) {
        release(&self.world, opens_a_profile);
        self.settle();
        self.check();
        let state = self.world.app.store().snapshot();
        let (needed, named) = (needed(&state), named(&self.world));
        let nobody_needs = |key: &&String| !needed.contains(*key) && state.tab(key).is_none();
        let waits = cleared_histories_of(&state, &ProfileId::default_profile());
        for key in self.left.iter().filter(nobody_needs) {
            let is_kept = self.excused.contains(key) && waits.iter().any(|(_, one)| one == key);
            if !named.contains(key) && !is_kept {
                self.broken
                    .push(format!("{:?}: {key} stays on disk", self.path));
            }
        }
        (named.len(), self.broken)
    }
}

#[derive(Default)]
struct Seen {
    walked: usize,
    named: usize,
    steps: BTreeSet<Step>,
    broken: Vec<String>,
}

fn walk(asleep: bool, path: &[Step], seen: &mut Seen) {
    let mut run = Run::new(asleep);
    for step in path {
        if !run.is_possible(*step) {
            return;
        }
        run.take(*step);
    }
    let next: Vec<Step> = STEPS.into_iter().filter(|s| run.is_possible(*s)).collect();
    seen.walked += 1;
    seen.steps.extend(path);
    let (named, mut broken) = run.finish();
    seen.named += named;
    if !broken.is_empty() {
        seen.broken.append(&mut broken);
        return;
    }
    if path.len() < LONGEST as usize {
        for step in next {
            walk(asleep, &[path, &[step]].concat(), seen);
        }
    }
}

#[test]
fn every_sequence_of_up_to_four_steps_tells_the_engine_exactly_what_nobody_needs() {
    let sequences: usize = (1..=LONGEST).map(|n| 2 * STEPS.len().pow(n)).sum();
    assert_eq!(sequences, SEQUENCES);
    let started = std::time::Instant::now();
    let walks: Vec<Seen> = std::thread::scope(|scope| {
        let mut walks = Vec::new();
        for asleep in [false, true] {
            for first in STEPS {
                walks.push(scope.spawn(move || {
                    let mut seen = Seen::default();
                    walk(asleep, &[first], &mut seen);
                    seen
                }));
            }
        }
        walks
            .into_iter()
            .map(|walk| walk.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    let walked: usize = walks.iter().map(|seen| seen.walked).sum();
    let named: usize = walks.iter().map(|seen| seen.named).sum();
    let mut broken: Vec<&String> = walks.iter().flat_map(|seen| &seen.broken).collect();
    let faults = broken.len();
    broken.truncate(20);
    assert_eq!(faults, 0, "{broken:#?}");
    let steps: BTreeSet<Step> = walks.into_iter().flat_map(|seen| seen.steps).collect();
    println!(
        "{SEQUENCES} sequences, {walked} of them with every step possible, {named} keys named, in {:?}",
        started.elapsed()
    );
    assert_eq!(steps, BTreeSet::from(STEPS));
    assert!(named > 0);
}
