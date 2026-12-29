use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use ardia_state::GroupId;
use ardia_state::actions::{Action, NewTab};
use ardia_state::model::{TabPage, TabPin};
use ardia_state::store::{SteppedClock, now_ms};
use ardia_state::tidy::{TidyScope, can_undo_tidy};
use tempfile::TempDir;

use super::edit;
use super::tidy_undo::{
    MINE, OTHER, START, is_pin, open_page, pin_page, rounds, show, tab_on, tidy, undo_if_offered,
};
use crate::rebase_tests::{default_profile, relaunch, session};
use crate::tests::{Mac, mac, open_win, pstr, tmp};

const SHELF: &str = "https://shelf.example/";
const KEPT: &str = "https://kept.example/";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Before {
    OnlyOneHadThePins,
    TwoHadThePins,
    TwoSyncedInAnotherFolder,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Return {
    IntoItsFolder,
    IntoANewFolder,
    AsATopApp,
    AsARow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shows {
    Open,
    Asleep,
    AsleepButSelected,
}

#[derive(Clone, Copy, Debug)]
enum Case {
    TidyTabs {
        returner: usize,
        sync_was_off: bool,
        comes_back: Option<Return>,
    },
    TidyPins {
        mine: Shows,
    },
}

#[derive(Clone, Copy, Debug)]
struct Situation {
    before: Before,
    tidier: usize,
    remover: usize,
    case: Case,
}

struct Desk {
    macs: [Mac; 3],
    folder: TempDir,
    _earlier: TempDir,
    _clock: SteppedClock,
}

fn fill(m: &Mac, second: &str) {
    let window = open_win(&m.store, &default_profile(), Some(START));
    let tabs = vec![open_page(m, &window, SHELF)];
    let name = "Shelf".to_owned();
    let pinned = true;
    edit(m, Action::GroupTabs { tabs, name, pinned });
    pin_page(m, &window, MINE);
    pin_page(m, &window, second);
}

impl Desk {
    fn new(before: Before, second: &str) -> Desk {
        let clock = SteppedClock::from(now_ms());
        let desk = Desk {
            macs: ["first", "second", "third"].map(mac),
            folder: tmp(),
            _earlier: tmp(),
            _clock: clock,
        };
        let [first, other, third] = &desk.macs;
        fill(first, second);
        if before == Before::OnlyOneHadThePins {
            open_win(&other.store, &default_profile(), Some(START));
        } else {
            fill(other, second);
        }
        open_win(&third.store, &default_profile(), Some(START));
        if before == Before::TwoSyncedInAnotherFolder {
            let path = other.turn_on_dir(desk._earlier.path());
            third.engine.enter_phrase(&path, &other.words()).unwrap();
            rounds(&[third, other]);
            other.engine.stop(false);
            third.engine.stop(false);
        }
        first.turn_on_dir(desk.folder.path());
        for m in [other, third] {
            desk.join(m, first);
            rounds(&[m, first]);
        }
        rounds(&desk.all());
        assert_eq!(desk.pins_of(MINE), [1; 3]);
        desk
    }

    fn all(&self) -> [&Mac; 3] {
        self.macs.each_ref()
    }

    fn join(&self, m: &Mac, from: &Mac) {
        let path = pstr(self.folder.path());
        m.engine.enter_phrase(&path, &from.words()).unwrap();
        m.cycles(2);
    }

    fn pins_of(&self, url: &str) -> [usize; 3] {
        self.all().map(|m| {
            let s = m.store.snapshot();
            let mut tabs = s.tabs.values().collect::<Vec<_>>();
            tabs.retain(|t| t.pin_home() == url && s.in_pinned_container(t.id.as_str()));
            tabs.len()
        })
    }

    fn restart(&mut self) {
        for m in &mut self.macs {
            let (was, launch) = (session(m), format!("{}-again", m.name));
            relaunch(m, was, &launch);
        }
        rounds(&self.all());
    }
}

fn put_back(m: &Mac, how: Return) {
    let tab = tab_on(m, MINE);
    let shelf = || -> GroupId {
        let s = m.store.snapshot();
        let mut groups = s.groups.values();
        groups.find(|g| g.name == "Shelf").unwrap().id.clone()
    };
    if how == Return::AsARow {
        let tabs = vec![tab.clone()];
        let group = shelf();
        edit(m, Action::DropIntoGroup { group, tabs });
    }
    let tabs = vec![tab.clone()];
    edit(
        m,
        match how {
            Return::IntoItsFolder => Action::DropIntoGroup {
                group: shelf(),
                tabs,
            },
            Return::IntoANewFolder => Action::GroupTabs {
                tabs,
                name: "Fresh".into(),
                pinned: true,
            },
            Return::AsATopApp => {
                let pin = Some(TabPin::TILE);
                Action::SetPin { tab, pin }
            }
            Return::AsARow => {
                let pin = Some(TabPin::Row);
                Action::SetPin { tab, pin }
            }
        },
    );
}

fn unpin(m: &Mac) {
    let tab = tab_on(m, MINE);
    let is_loose = m.store.snapshot().tabs[&tab].pin.is_some();
    edit(
        m,
        if is_loose {
            Action::SetPin { tab, pin: None }
        } else {
            Action::RemoveFromGroups { tabs: vec![tab] }
        },
    );
}

fn tabs_case(situation: Situation) {
    let Case::TidyTabs {
        returner,
        sync_was_off,
        comes_back,
    } = situation.case
    else {
        return;
    };
    let mut desk = Desk::new(situation.before, KEPT);
    let tidier = &desk.macs[situation.tidier];
    let remover = &desk.macs[situation.remover];
    let away = &desk.macs[returner];
    let mine = tab_on(tidier, MINE);
    for m in [tidier, remover] {
        show(m, &tab_on(m, MINE), TabPage::LOADED);
    }
    let tab = mine.clone();
    edit(tidier, Action::ActivateTab { tab });
    if sync_was_off {
        away.engine.stop(false);
    }
    unpin(remover);
    rounds(&[tidier, remover]);
    assert!(!is_pin(tidier, &mine), "it is still a pin");
    let window = tidier.store.snapshot().tabs[&mine].window_id.clone();
    let tab = NewTab {
        url: Some(OTHER.into()),
        background: true,
        ..NewTab::default()
    };
    edit(tidier, Action::NewTab { window, tab });
    let tidied = tidy(tidier, &mine, TidyScope::Tabs);
    rounds(&[tidier, remover]);

    if let Some(how) = comes_back {
        put_back(away, how);
    }
    if sync_was_off {
        desk.join(away, remover);
    }
    away.cycles(2);
    tidier.cycles(1);
    rounds(&desk.all());
    let synced = desk.pins_of(MINE);
    let expected = [usize::from(comes_back.is_some()); 3];
    if comes_back != Some(Return::AsATopApp) || sync_was_off {
        assert_eq!(synced, expected, "who has the pin before Undo");
    }
    let offered = can_undo_tidy(&tidier.store.snapshot(), &tidied);
    assert_eq!(offered, synced[situation.tidier] == 0, "Undo is offered");

    undo_if_offered(tidier, tidied);
    rounds(&desk.all());
    assert_eq!(desk.pins_of(MINE), synced, "Undo changed who has the pin");
    if offered {
        let s = tidier.store.snapshot();
        assert!(s.group_of(mine.as_str()).is_none(), "Undo did nothing");
    }
    desk.restart();
    assert_eq!(desk.pins_of(MINE), synced, "a restart after Undo");
    assert_eq!(desk.pins_of(KEPT), [1; 3]);
}

fn pins_case(situation: Situation) {
    let Case::TidyPins { mine: shows } = situation.case else {
        return;
    };
    let mut desk = Desk::new(situation.before, OTHER);
    let tidier = &desk.macs[situation.tidier];
    let remover = &desk.macs[situation.remover];
    let mine = tab_on(tidier, MINE);
    if shows != Shows::Asleep {
        let tab = mine.clone();
        edit(tidier, Action::ActivateTab { tab });
    }
    let page = match shows {
        Shows::Open => TabPage::LOADED,
        Shows::Asleep | Shows::AsleepButSelected => TabPage::ASLEEP,
    };
    show(tidier, &mine, page);
    let tidied = tidy(tidier, &mine, TidyScope::Pins);
    rounds(&desk.all());
    unpin(remover);
    rounds(&desk.all());
    assert_eq!(desk.pins_of(MINE), [0; 3], "the pin was removed");

    let offered = can_undo_tidy(&tidier.store.snapshot(), &tidied);
    assert_eq!(offered, shows == Shows::Asleep, "Undo is offered");
    undo_if_offered(tidier, tidied);
    rounds(&desk.all());
    assert_eq!(desk.pins_of(MINE), [0; 3], "Undo pinned it again");
    desk.restart();
    assert_eq!(desk.pins_of(MINE), [0; 3], "a restart after Undo");
    assert_eq!(desk.pins_of(OTHER), [1; 3]);
}

fn situations() -> Vec<Situation> {
    let befores = [
        Before::OnlyOneHadThePins,
        Before::TwoHadThePins,
        Before::TwoSyncedInAnotherFolder,
    ];
    let returns = [
        None,
        Some(Return::IntoItsFolder),
        Some(Return::IntoANewFolder),
        Some(Return::AsATopApp),
        Some(Return::AsARow),
    ];
    let mut all = Vec::new();
    for before in befores {
        for (tidier, remover) in (0..9).map(|n| (n / 3, n % 3)) {
            if tidier == remover {
                continue;
            }
            let returner = 3 - tidier - remover;
            let tabs = returns.into_iter().flat_map(|comes_back| {
                [false, true].map(|sync_was_off| Case::TidyTabs {
                    returner,
                    sync_was_off,
                    comes_back,
                })
            });
            let pins = [Shows::Open, Shows::Asleep, Shows::AsleepButSelected]
                .map(|mine| Case::TidyPins { mine });
            all.extend(tabs.chain(pins).map(|case| Situation {
                before,
                tidier,
                remover,
                case,
            }));
        }
    }
    all
}

#[test]
fn undoing_tidy_never_changes_which_computers_have_a_pin() {
    let all = situations();
    assert_eq!(all.len(), 234);
    let (next, wrong) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let work = || {
        while let Some(situation) = all.get(next.fetch_add(1, Ordering::Relaxed)) {
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                tabs_case(*situation);
                pins_case(*situation);
            }));
            if ran.is_err() {
                wrong.lock().unwrap().push(format!("{situation:?}"));
            }
        }
    };
    let workers = std::thread::available_parallelism().map_or(4, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(work);
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{} of 234: {wrong:#?}", wrong.len());
}
