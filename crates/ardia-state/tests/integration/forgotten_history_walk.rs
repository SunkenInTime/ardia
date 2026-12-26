use crate::common::World;
use crate::forgotten_history_keys::{cleared_by, first_lost_history, sent};
use ardia_state::actions::{Action, NewTab, PageUpdate};
use ardia_state::closed::{
    HistoryKeys, can_undo_clear, cleared_histories_of, recently_closed_to_clear,
    without_left_histories,
};
use ardia_state::ids::{IdGen, ProfileId, TabId};
use ardia_state::model::{Millis, TabPin};
use ardia_state::windows::WindowKind;
use ardia_state::{BrowserState, WindowId};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Close,
    ClosePin,
    LeaveHome,
    ClearUnpinned,
    ClearTheList,
    Undo,
    Reopen,
    Load,
    Sleep,
    Pin,
    Unpin,
    NewTab,
    CloseOrOpenTheWindow,
}

const STEPS: [Step; 13] = [
    Step::Close,
    Step::ClosePin,
    Step::LeaveHome,
    Step::ClearUnpinned,
    Step::ClearTheList,
    Step::Undo,
    Step::Reopen,
    Step::Load,
    Step::Sleep,
    Step::Pin,
    Step::Unpin,
    Step::NewTab,
    Step::CloseOrOpenTheWindow,
];
const LONGEST: u32 = 6;
const SEQUENCES: usize = 5_229_042;

#[derive(Default)]
struct Seen {
    walked: usize,
    reached: BTreeSet<String>,
    broken: Vec<String>,
}

struct Place {
    state: BrowserState,
    now: Millis,
    work: ProfileId,
    path: Vec<Step>,
    cleared: HistoryKeys,
    forgotten: BTreeSet<String>,
    on_disk: BTreeSet<String>,
}

fn closed_by_a_person(step: Step, before: &BrowserState, after: &BrowserState) -> BTreeSet<String> {
    if !matches!(
        step,
        Step::Close | Step::ClearUnpinned | Step::CloseOrOpenTheWindow
    ) {
        return BTreeSet::new();
    }
    let tabs = before.tabs.values();
    tabs.filter(|tab| tab.pin.is_none() || tab.page.has_page())
        .filter(|tab| !tab.url.is_empty())
        .filter(|tab| after.tab(tab.id.as_str()).is_none())
        .map(|tab| tab.history_key().to_string())
        .collect()
}

fn window_of(state: &BrowserState, work: &ProfileId) -> Option<WindowId> {
    let mut windows = state.windows.values();
    windows
        .find(|w| w.profile_id == *work)
        .map(|w| w.id.clone())
}

fn waited_for(state: &BrowserState) -> BTreeSet<String> {
    let waiting = state.tabs.values().filter_map(|t| t.page.pending_restore());
    waiting.map(str::to_owned).collect()
}

fn parked(state: &BrowserState) -> BTreeSet<String> {
    let pins = state.persisted.parked_pins.values().flat_map(|p| &p.tabs);
    pins.filter_map(|pin| pin.restore_from.clone()).collect()
}

fn listed(state: &BrowserState) -> BTreeSet<String> {
    let closed = &state.closed;
    assert!(closed.groups.is_empty() && closed.deleted_groups.is_empty());
    let rows = closed.tabs.iter().chain(closed.all_cleaned());
    let keys = rows.flat_map(|row| {
        [
            row.tab_id.as_ref().map(TabId::to_string),
            row.restore_from.clone(),
        ]
    });
    let tabs = closed.windows.iter().flat_map(|window| &window.tabs);
    keys.chain(tabs.map(|tab| tab.tab_id.as_ref().map(TabId::to_string)))
        .flatten()
        .collect()
}

fn undoable(state: &BrowserState) -> BTreeSet<String> {
    let undos = state.cleared.iter();
    let working = undos.filter(|(window, _)| can_undo_clear(state, window));
    let rows = working.flat_map(|(_, undo)| &undo.entries);
    rows.flat_map(|row| {
        [
            row.tab_id.as_ref().map(TabId::to_string),
            row.restore_from.clone(),
        ]
    })
    .flatten()
    .collect()
}

impl Place {
    fn start() -> Self {
        let mut w = World::new();
        let work = w.create_profile("Work");
        w.open();
        let window = w
            .act(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(work.clone()),
                url: Some("https://one.example/".into()),
                frame: None,
            })
            .window
            .expect("a window");
        w.open_tab(&window, "https://two.example/");
        w.open_tab(&window, "https://three.example/");
        Place {
            state: w.state,
            now: w.now,
            work,
            path: Vec::new(),
            cleared: HistoryKeys::new(),
            forgotten: BTreeSet::new(),
            on_disk: BTreeSet::new(),
        }
    }

    fn action(&self, step: Step) -> Option<Action> {
        let state = &self.state;
        let Some(window) = window_of(state, &self.work) else {
            return (step == Step::CloseOrOpenTheWindow).then(|| Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(self.work.clone()),
                url: Some("https://again.example/".into()),
                frame: None,
            });
        };
        let shown = &state.windows[&window];
        let tabs = || shown.tab_ids.iter().filter_map(|id| state.tabs.get(id));
        let loose = || tabs().find(|t| t.pin.is_none()).map(|t| t.id.clone());
        let pinned = || tabs().find(|t| t.pin.is_some()).map(|t| t.id.clone());
        let close = |tab: TabId| Action::CloseTabs {
            tabs: vec![tab],
            last_closes_window: false,
        };
        let has_rows = !recently_closed_to_clear(state, Some(&window)).is_empty();
        match step {
            Step::Close => loose().map(close),
            Step::ClosePin => pinned().map(close),
            Step::LeaveHome => pinned().map(|tab| Action::UpdatePage {
                tab,
                update: PageUpdate {
                    url: Some(format!("https://away-{}.example/", self.path.len())),
                    loading: Some(false),
                    ..PageUpdate::default()
                },
            }),
            Step::ClearUnpinned => loose().map(|_| Action::ClearUnpinned { window }),
            Step::ClearTheList => has_rows.then_some(Action::ClearRecentlyClosed {
                window: Some(window),
            }),
            Step::Undo => state
                .cleared
                .contains_key(&window)
                .then_some(Action::UndoClear { window }),
            Step::Reopen => has_rows.then_some(Action::ReopenClosed {
                window: Some(window),
            }),
            Step::Load => tabs()
                .find(|t| t.page.pending_restore().is_some())
                .map(|t| Action::UpdatePage {
                    tab: t.id.clone(),
                    update: PageUpdate {
                        url: Some(format!("https://loaded-{}.example/", self.path.len())),
                        loading: Some(false),
                        ..PageUpdate::default()
                    },
                }),
            Step::Sleep => tabs()
                .find(|t| !t.page.is_asleep() && shown.active_tab() != Some(&t.id))
                .map(|t| Action::SleepTabs {
                    tabs: vec![t.id.clone()],
                }),
            Step::Pin => loose().map(|tab| Action::SetPin {
                tab,
                pin: Some(TabPin::Row),
            }),
            Step::Unpin => pinned().map(|tab| Action::SetPin { tab, pin: None }),
            Step::NewTab => Some(Action::NewTab {
                window,
                tab: NewTab {
                    url: Some(format!("https://new-{}.example/", self.path.len())),
                    ..NewTab::default()
                },
            }),
            Step::CloseOrOpenTheWindow => Some(Action::CloseWindow { window }),
        }
    }

    fn after(&self, step: Step, seen: &mut Seen) -> Option<Place> {
        let action = self.action(step)?;
        let window = window_of(&self.state, &self.work);
        let taken = match step {
            Step::ClearTheList => cleared_by(&self.state, window.as_ref()),
            _ => HistoryKeys::new(),
        };
        let went = sent(&self.state, &self.cleared);
        let mut w = World {
            state: self.state.clone(),
            ids: IdGen::with_launch(format!("s{}", self.path.len())),
            now: self.now,
        };
        w.try_act(action).ok()?;
        let waits = cleared_histories_of(&w.state, &self.work);
        let mut unknown = sent(&w.state, &taken);
        unknown.retain(|key| !waits.iter().any(|(_, waiting)| waiting == key));
        w.state = without_left_histories(&w.state, &taken).unwrap_or(w.state);
        let mut path = self.path.clone();
        path.push(step);
        let mut cleared = self.cleared.clone();
        cleared.extend(
            taken
                .iter()
                .filter(|key| !self.cleared.contains(key))
                .cloned(),
        );

        let state = &w.state;
        let (waited, parked, listed) = (waited_for(state), parked(state), listed(state));
        let undoable = undoable(state);
        let needed: BTreeSet<&String> = waited
            .iter()
            .chain(&parked)
            .chain(&listed)
            .chain(&undoable)
            .collect();
        let sent_now: BTreeSet<String> = sent(state, &cleared).into_iter().collect();
        let mut broken = Vec::new();
        if !unknown.is_empty() {
            broken.push(format!("{path:?}: a refusal would lose {unknown:?}"));
        }
        for (_, key) in &cleared {
            if sent_now.contains(key) != needed.contains(key) {
                continue;
            }
            broken.push(format!(
                "{path:?}: {key} is both needed and sent, or neither, waited for {waited:?}, parked {parked:?}, listed {listed:?}, undoable {undoable:?}"
            ));
        }
        if let Some(key) = went.iter().find(|key| waited.contains(*key)) {
            broken.push(format!("{path:?} waits for {key}, which went before"));
        }
        if let Some(key) = self.forgotten.iter().find(|key| needed.contains(key)) {
            broken.push(format!("{path:?} needs {key}, which is gone"));
        }
        if let Some(key) = first_lost_history(&w, &cleared) {
            broken.push(format!("{path:?}: one more step needs {key}, which went"));
        }

        let mut forgotten = self.forgotten.clone();
        forgotten.extend(
            sent(state, &taken)
                .into_iter()
                .filter(|key| state.tab(key).is_none()),
        );
        let mut on_disk = self.on_disk.clone();
        if step == Step::Load {
            for key in waited_for(&self.state).difference(&waited) {
                on_disk.remove(key);
            }
        }
        let mut promised = closed_by_a_person(step, &self.state, state);
        if step == Step::ClearTheList {
            promised.extend(on_disk.iter().cloned());
        }
        on_disk.extend(promised.iter().cloned());
        let left = &state.closed.left_histories;
        let is_left = |key: &String| left.iter().any(|row| row.key == *key);
        if let Some(key) = needed.iter().find(|key| is_left(key)) {
            broken.push(format!("{path:?}: {key} is needed and counts as left"));
        }
        let is_kept =
            |key: &String| needed.contains(key) || is_left(key) || state.tab(key).is_some();
        let is_done = |key: &String| forgotten.contains(key) || is_kept(key);
        if let Some(key) = promised.iter().find(|key| !is_done(key)) {
            broken.push(format!(
                "{path:?}: nobody needs {key}, and it stays on disk"
            ));
        }
        on_disk.retain(is_kept);
        seen.walked += 1;
        if !broken.is_empty() {
            seen.broken.append(&mut broken);
            return None;
        }
        let mut reached = |what: &str, happened: bool| {
            if happened {
                seen.reached.insert(what.to_owned());
            }
        };
        reached(&format!("{step:?}"), true);
        reached("a history went to the engine", !forgotten.is_empty());
        let stale = |undo: &ardia_state::closed::ClearedTabs| {
            let mut ids = undo.entries.iter().filter_map(|e| e.tab_id.as_ref());
            ids.any(|id| forgotten.contains(id.as_str()))
        };
        reached(
            "the history of an undo that no longer works went",
            state.cleared.values().any(stale),
        );
        let cleared_and = |kept: &BTreeSet<String>| cleared.iter().any(|(_, k)| kept.contains(k));
        reached("a cleared pin was parked", cleared_and(&parked));
        reached("an undo needed a history", !undoable.is_empty());
        reached("a parked pin left its page behind", !left.is_empty());
        Some(Place {
            state: w.state,
            now: w.now,
            work: self.work.clone(),
            path,
            cleared,
            forgotten,
            on_disk,
        })
    }

    fn walk(&self, seen: &mut Seen) {
        if self.path.len() == LONGEST as usize {
            return;
        }
        for step in STEPS {
            if let Some(next) = self.after(step, seen) {
                next.walk(seen);
            }
        }
    }
}

#[test]
fn every_sequence_of_up_to_six_steps_names_exactly_the_histories_nobody_needs() {
    let sequences: usize = (1..=LONGEST).map(|n| STEPS.len().pow(n)).sum();
    assert_eq!(sequences, SEQUENCES);
    let started = std::time::Instant::now();
    let walks: Vec<Seen> = std::thread::scope(|scope| {
        let walks = STEPS.map(|first| {
            scope.spawn(move || {
                let mut seen = Seen::default();
                if let Some(next) = Place::start().after(first, &mut seen) {
                    next.walk(&mut seen);
                }
                seen
            })
        });
        walks
            .into_iter()
            .map(|walk| walk.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    let walked: usize = walks.iter().map(|seen| seen.walked).sum();
    let broken: Vec<&String> = walks.iter().flat_map(|seen| &seen.broken).collect();
    let mut shortest = broken.clone();
    shortest.sort_by_key(|said| said.split(']').next().map(|path| path.matches(',').count()));
    shortest.truncate(20);
    assert!(broken.is_empty(), "{} faults: {shortest:#?}", broken.len());
    let reached: BTreeSet<String> = walks.into_iter().flat_map(|seen| seen.reached).collect();
    println!(
        "{SEQUENCES} sequences, {walked} of them with every step possible, in {:?}",
        started.elapsed()
    );
    let mut wanted: BTreeSet<String> = STEPS.iter().map(|step| format!("{step:?}")).collect();
    wanted.extend(
        [
            "a history went to the engine",
            "the history of an undo that no longer works went",
            "a cleared pin was parked",
            "an undo needed a history",
            "a parked pin left its page behind",
        ]
        .map(str::to_owned),
    );
    assert_eq!(reached, wanted);
}
