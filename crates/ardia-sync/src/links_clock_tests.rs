use ardia_state::sync_engine::scope::{
    Listing, ScopeOptions, SyncScopeArgs, Transport, TransportError, restore_saved, sync_scope,
};
use ardia_state::sync_engine::{Adapter, Clock};

use super::*;
use crate::commits::{Live, note_clock_moves_saved, unsaved_clock_moves};

const NOW: i64 = 1_790_000_000_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

fn at(wall: i64) -> Clocks {
    Clocks { wall, passed: 0 }
}

struct EmptyFolder;

impl Transport for EmptyFolder {
    fn write(&self, _: &str, _: &str) -> Result<String, TransportError> {
        unreachable!()
    }
    fn read(&self, _: &str, _: &[String]) -> Result<Listing, TransportError> {
        Ok(Listing::default())
    }
    fn remove(&self, _: &str, _: &[String]) -> Result<(), TransportError> {
        Ok(())
    }
}

fn joining() -> SyncDoc {
    SyncDoc {
        joining: true,
        setup_at: Some(NOW),
        ..SyncDoc::default()
    }
}

fn syncs(scopes: &mut Scopes, now: i64) {
    let mut adapters: Vec<Box<dyn Adapter>> = Vec::new();
    sync_scope(SyncScopeArgs {
        scope: APP_SCOPE,
        state: scopes.get_mut(APP_SCOPE).unwrap(),
        transport: &EmptyFolder,
        adapters: &mut adapters,
        clock: &mut Clock::new("ME", None),
        device: "ME",
        now: &|| now,
        options: ScopeOptions {
            through_sleep: &|| 0,
            ..ScopeOptions::default()
        },
    })
    .unwrap();
}

#[test]
fn a_corrected_clock_does_not_end_the_wait_before_pairing() {
    for moved in [-300 * DAY, -2 * DAY, 2 * DAY, 300 * DAY] {
        for during_the_sync in [false, true] {
            let case = format!("{moved}, {during_the_sync}");
            let (mut doc, mut scopes) = (joining(), Scopes::new());
            app_scope_of(&mut doc, &mut scopes, at(NOW));
            syncs(&mut scopes, NOW);
            if !during_the_sync {
                app_scope_of(&mut doc, &mut scopes, at(NOW + moved));
            }
            syncs(&mut scopes, NOW + moved);
            let app = scopes.get_mut(APP_SCOPE).unwrap();
            let state = BrowserState::from_session(Default::default(), 1);
            settle_after_app(&mut doc, app, &state);
            assert_eq!(doc.setup_at, Some(NOW + moved), "{case}");
            assert_eq!(app.await_remote, Some(true), "{case}");
            for jumps_again in [-2 * DAY, 0, 2 * DAY] {
                let now = NOW + moved + jumps_again;
                assert!(!ready_to_pair(&doc, app, at(now)), "{case}, {jumps_again}");
            }
        }
    }
}

#[test]
fn the_wait_before_pairing_ends_after_a_day() {
    for (hours, over) in [(0, false), (24, false), (25, true)] {
        let (mut doc, mut scopes) = (joining(), Scopes::new());
        let now = NOW + hours * HOUR;
        app_scope_of(&mut doc, &mut scopes, at(now));
        let app = &scopes[APP_SCOPE];
        assert_eq!(app.await_remote.is_none(), over, "{hours}");
        assert_eq!(ready_to_pair(&doc, app, at(now)), over);
    }
}

#[test]
fn a_setup_time_ahead_of_the_clock_waits_a_day_and_no_longer() {
    for ahead in [2 * HOUR, 5 * DAY, 300 * DAY] {
        let mut doc = joining();
        doc.setup_at = Some(NOW + ahead);
        app_scope_of(&mut doc, &mut Scopes::new(), at(NOW));
        assert_eq!(doc.setup_at, Some(NOW), "{ahead}: counts as now");
        for (hours, over) in [(1, false), (23, false), (25, true)] {
            let (mut relaunched, now) = (Scopes::new(), NOW + hours * HOUR);
            app_scope_of(&mut doc, &mut relaunched, at(now));
            let ready = ready_to_pair(&doc, &relaunched[APP_SCOPE], at(now));
            assert_eq!(ready, over, "{ahead}, {hours}");
            assert_eq!(doc.setup_at, Some(NOW), "{ahead}, {hours}");
        }
    }
}

#[test]
fn the_setup_time_of_a_computer_that_has_joined_stays_as_it_is() {
    let mut doc = SyncDoc {
        joining: false,
        ..joining()
    };
    doc.setup_at = Some(NOW + DAY);
    let mut scopes = Scopes::new();
    for now in [NOW, NOW + 9 * DAY, NOW - 9 * DAY] {
        app_scope_of(&mut doc, &mut scopes, at(now));
        assert_eq!(doc.setup_at, Some(NOW + DAY));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    TimePasses,
    ClockJumpsAhead,
    ClockJumpsBack,
    RoundStarts,
    AppScopeSyncs,
    Saves,
    SavesASetting,
    GoesBackToTheSavedState,
    Restarts,
}

const EVENTS: [Event; 9] = [
    Event::TimePasses,
    Event::ClockJumpsAhead,
    Event::ClockJumpsBack,
    Event::RoundStarts,
    Event::AppScopeSyncs,
    Event::Saves,
    Event::SavesASetting,
    Event::GoesBackToTheSavedState,
    Event::Restarts,
];

struct Computer {
    doc: parking_lot::Mutex<SyncDoc>,
    scopes: Scopes,
    saved_doc: SyncDoc,
    saved_scopes: Scopes,
    clocks: Clocks,
    waited: i64,
    since_start: i64,
    jump_unsaved: bool,
    jump_lost: bool,
}

impl Computer {
    fn joins() -> Computer {
        let (mut doc, mut scopes) = (joining(), Scopes::new());
        app_scope_of(&mut doc, &mut scopes, at(NOW));
        scopes.get_mut(APP_SCOPE).unwrap().await_since = Some(NOW);
        Computer {
            saved_doc: doc.clone(),
            saved_scopes: scopes.clone(),
            doc: parking_lot::Mutex::new(doc),
            scopes,
            clocks: at(NOW),
            waited: 0,
            since_start: 0,
            jump_unsaved: false,
            jump_lost: false,
        }
    }

    fn jumps(&mut self, by: i64) {
        self.clocks.wall += by;
        self.jump_unsaved = true;
    }

    fn fork(&self) -> Computer {
        let scopes = self.scopes.iter();
        Computer {
            doc: parking_lot::Mutex::new(self.doc.lock().clone()),
            scopes: scopes
                .map(|(name, state)| (name.clone(), state.clone_with_clock()))
                .collect(),
            saved_doc: self.saved_doc.clone(),
            saved_scopes: self.saved_scopes.clone(),
            ..*self
        }
    }

    fn follows_the_clock(&mut self) {
        follow_before_saving(&self.doc, &mut self.scopes, &mut Live::None, self.clocks);
    }

    fn does(&mut self, event: Event) {
        match event {
            Event::TimePasses => {
                self.clocks.wall += 13 * HOUR;
                self.clocks.passed += 13 * HOUR;
                self.waited += 13 * HOUR;
                self.since_start += 13 * HOUR;
            }
            Event::ClockJumpsAhead => self.jumps(5 * DAY),
            Event::ClockJumpsBack => self.jumps(-5 * DAY),
            Event::RoundStarts => {
                app_scope_of(self.doc.get_mut(), &mut self.scopes, self.clocks);
            }
            Event::AppScopeSyncs => {
                let app = self.scopes.get_mut(APP_SCOPE).unwrap();
                app.follow_computer_clock(self.clocks);
            }
            Event::Saves => {
                self.follows_the_clock();
                self.saved_doc = self.doc.lock().clone();
                self.saved_scopes = self.scopes.clone();
                note_clock_moves_saved(&self.saved_scopes, &mut self.scopes);
                self.jump_unsaved = false;
            }
            Event::SavesASetting => {
                self.follows_the_clock();
                self.saved_doc.setup_at = self.doc.lock().setup_at;
                let moves = unsaved_clock_moves(&self.saved_scopes, &self.scopes, &[]);
                self.saved_scopes.extend(moves);
                note_clock_moves_saved(&self.saved_scopes, &mut self.scopes);
                self.jump_unsaved = false;
            }
            Event::GoesBackToTheSavedState => {
                restore_saved(&mut self.scopes, self.saved_scopes.clone());
            }
            Event::Restarts => {
                self.doc = parking_lot::Mutex::new(self.saved_doc.clone());
                self.scopes = self.saved_scopes.clone();
                self.since_start = 0;
                self.jump_lost |= self.jump_unsaved;
                self.does(Event::Saves);
            }
        }
    }

    fn waits(&self) -> (i64, i64) {
        let app = &self.scopes[APP_SCOPE];
        let (now, setup) = (app.waits_now(self.clocks), self.doc.lock().setup_at);
        (now - setup.unwrap(), now - app.await_since.unwrap())
    }
}

fn try_every_order(computer: &Computer, done: &mut Vec<Event>, tried: &mut (usize, usize)) {
    if done.len() == 6 {
        return;
    }
    for event in EVENTS {
        let mut computer = computer.fork();
        computer.does(event);
        done.push(event);
        let looks_at_the_clock = matches!(
            event,
            Event::RoundStarts | Event::Saves | Event::SavesASetting | Event::Restarts
        );
        if looks_at_the_clock && computer.jump_lost {
            tried.1 += 1;
            if computer.since_start > DAY {
                let app = &computer.scopes[APP_SCOPE];
                let over = pairing_overdue(&computer.doc.lock(), app, computer.clocks);
                assert!(over, "{done:?}");
            }
        } else if looks_at_the_clock {
            tried.0 += 1;
            let waited = computer.waited;
            assert_eq!(computer.waits(), (waited, waited), "{done:?}");
        }
        try_every_order(&computer, done, tried);
        done.pop();
    }
}

#[test]
fn no_order_of_jumps_saves_and_restarts_changes_a_wait_that_was_saved() {
    let mut tried = (0, 0);
    try_every_order(&Computer::joins(), &mut Vec::new(), &mut tried);
    let (kept, lost) = tried;
    assert!(kept > 100_000 && lost > 10_000, "{kept} kept, {lost} lost");
}
