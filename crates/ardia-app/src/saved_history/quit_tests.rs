use ardia_engine::{BrowserEngine as _, EngineEvent};
use ardia_state::TabId;
use ardia_state::actions::Action;
use serde_json::json;

use crate::tab_lifecycle::tests::World;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    SavedFile,
    Reopened,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Answer,
    Quit,
    Cancel,
}

struct Restoring {
    world: World,
    tab: TabId,
    pages: usize,
    answered: bool,
    _folder: tempfile::TempDir,
}

impl Restoring {
    fn new(route: Route) -> Self {
        let world = World::new(1);
        let folder = tempfile::tempdir().unwrap();
        let (app, engine) = (&world.app, &world.engine);
        engine.set_profile_root(folder.path().to_string_lossy());
        app.bridge.lock().profile_paths.clear();
        let history = r#"["https://before.example/","https://front.example/"]"#;
        engine.set_service_handler("ac_tab_history_generation", |_, _| {
            Ok(json!({ "generation": "g" }))
        });
        engine.set_service_handler("ac_tab_restore_take", move |_, _| {
            Ok(json!({ "state": history }))
        });
        engine
            .gate()
            .hold_services(&["ac_tab_history_generation", "ac_tab_restore_take"]);
        let tab = match route {
            Route::SavedFile => {
                let tab = world.front.clone();
                let file = super::history_file(&folder.path().join("Default"), &tab);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                let saved = json!({
                    "version": 1,
                    "state": history,
                    "url": "https://front.example/",
                    "generation": "g",
                });
                std::fs::write(&file, saved.to_string()).unwrap();
                let page = world.engine_tab(&tab);
                app.unbind_tab(&tab);
                engine.close_now(page).unwrap();
                app.bridge.lock().lifecycle.history_pages.unload(&tab);
                app.mark_dirty();
                tab
            }
            Route::Reopened => {
                let window = app.store().snapshot().window_order[0].clone();
                app.dispatch_quietly(Action::CloseTabs {
                    tabs: vec![world.front.clone()],
                    last_closes_window: false,
                });
                world.pump();
                app.dispatch_quietly(Action::ReopenClosed {
                    window: Some(window.clone()),
                });
                let state = app.store().snapshot();
                state.active_tab(window.as_str()).unwrap().id.clone()
            }
        };
        world.pump();
        let waiting = app.bridge.lock().runtime(&tab).engine.pending_restore;
        assert!(waiting.is_some(), "{route:?} isn't waiting for its history");
        assert_eq!(app.engine_tab(&tab), None);
        let pages = engine.live_tabs().len();
        Self {
            world,
            tab,
            pages,
            answered: false,
            _folder: folder,
        }
    }

    fn take(&mut self, step: Step) {
        let (app, engine) = (&self.world.app, &self.world.engine);
        match step {
            Step::Answer => {
                engine.gate().stop_holding();
                assert!(engine.gate().release_all() > 0);
                self.answered = true;
            }
            Step::Quit => app.quit_now(),
            Step::Cancel => engine.emit(EngineEvent::QuitCancelled),
        }
        for _ in 0..3 {
            app.poll_parked();
            self.world.pump();
        }
    }

    fn check(&self, taken: &str) {
        let (app, engine) = (&self.world.app, &self.world.engine);
        let opened = engine.live_tabs().len() - self.pages;
        if !self.answered {
            assert_eq!(opened, 0, "{taken}: a page opened before its history came");
        } else if !app.is_shutting_down() {
            assert_eq!(opened, 1, "{taken}: the tab needs one page");
            let page = self.world.engine_tab(&self.tab);
            assert_eq!(
                engine.navigation_entries(page).unwrap().len(),
                2,
                "{taken}: the tab lost its history"
            );
        }
    }
}

fn orders() -> Vec<Vec<Step>> {
    use Step::{Answer, Cancel, Quit};
    let mut orders = Vec::new();
    let mut open = vec![Vec::new()];
    while let Some(taken) = open.pop() {
        for next in [Answer, Quit, Cancel] {
            let quits = taken.iter().filter(|step| **step == Quit).count();
            let cancels = taken.iter().filter(|step| **step == Cancel).count();
            let possible = match next {
                Answer => !taken.contains(&Answer),
                Quit => quits == cancels && quits < 2,
                Cancel => cancels < quits,
            };
            if possible {
                let mut taken = taken.clone();
                taken.push(next);
                open.push(taken);
            }
        }
        orders.push(taken);
    }
    orders
}

#[test]
fn a_history_that_arrives_while_quitting_opens_no_page_and_a_cancelled_quit_restores_it() {
    let orders = orders();
    assert_eq!(orders.len(), 20);
    for route in [Route::SavedFile, Route::Reopened] {
        for order in &orders {
            let mut restoring = Restoring::new(route);
            for (index, step) in order.iter().enumerate() {
                let quitting = restoring.world.app.is_shutting_down();
                let before = restoring.world.engine.live_tabs().len();
                restoring.take(*step);
                let taken = format!("{route:?} {:?}", &order[..=index]);
                if quitting && *step != Step::Cancel {
                    let after = restoring.world.engine.live_tabs().len();
                    assert_eq!(after, before, "{taken}: a page opened while quitting");
                }
                restoring.check(&taken);
            }
        }
    }
}

#[test]
fn asking_for_a_tabs_page_while_quitting_opens_none() {
    let world = World::new(1);
    let (app, engine) = (&world.app, &world.engine);
    let tab = &world.front;
    let page = world.engine_tab(tab);
    app.unbind_tab(tab);
    engine.close_now(page).unwrap();
    let state = app.store().snapshot();
    let window = state.tabs[tab].window_id.clone();
    let engine_window = app.engine_window(&window).unwrap();
    let shared = app.engine().unwrap();
    let pages = engine.live_tabs();
    app.quit_now();
    assert_eq!(
        app.materialize(&state, tab, &window, engine_window, &shared),
        None
    );
    world.pump();
    assert_eq!(engine.live_tabs(), pages);
    engine.emit(EngineEvent::QuitCancelled);
    world.pump();
    assert!(
        app.engine_tab(tab).is_some(),
        "the tab stays without a page"
    );
}
