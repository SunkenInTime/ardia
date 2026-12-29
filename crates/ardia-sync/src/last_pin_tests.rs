use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use ardia_state::actions::{Action, NewTab, PageUpdate, ProfilePatch};
use ardia_state::ids::IdGen;
use ardia_state::model::{Orientation, TabPin};
use ardia_state::persistence::session::{LoadOptions, session_from_doc};
use ardia_state::{BrowserState, BrowserStore, ProfileId, TabId, WindowId};
use serde_json::Value;

use super::adapters::pinned::pinned_members;
use super::rebase_tests::{create_profile, default_profile};
use super::tests::{Mac, folder_files, mac, open_engine, open_win, pstr, tmp};

const PAGES: [&str; 4] = [
    "https://one.example/",
    "https://two.example/",
    "https://three.example/",
    "https://four.example/",
];
const KINDS: [&str; 3] = ["Top App", "row", "folder"];

struct Macs {
    folder: tempfile::TempDir,
    macs: Vec<Mac>,
    work: Vec<ProfileId>,
    away: Option<usize>,
}

impl Macs {
    fn new(kind: &str, pages: &[&str], hidden: &[bool]) -> Macs {
        let named = |n| mac(&format!("pc-{n}"));
        let macs: Vec<Mac> = (0..hidden.len()).map(named).collect();
        let work = macs.iter().map(|m| create_profile(&m.store, "Work"));
        let work = work.collect();
        let (folder, away) = (tmp(), None);
        let all = Macs {
            folder,
            macs,
            work,
            away,
        };
        for m in &all.macs {
            open_win(&m.store, &default_profile(), Some("https://front.example/"));
        }
        all.show(0);
        for page in pages {
            all.pin(0, page, kind);
        }
        let path = pstr(all.folder.path());
        all.macs[0].engine.turn_on(&path).unwrap();
        all.macs[0].cycles(2);
        for m in &all.macs[1..] {
            m.engine.enter_phrase(&path, &all.macs[0].words()).unwrap();
        }
        all.sync(4);
        for n in 1..hidden.len() {
            all.show(n);
        }
        all.sync(3);
        for n in (0..hidden.len()).filter(|n| hidden[*n]) {
            all.hide(n);
        }
        all.sync(3);
        for n in 0..hidden.len() {
            assert_eq!(all.pins(n), once(pages), "{kind}: the start on {n}");
        }
        all
    }

    fn sync(&self, rounds: usize) {
        for _ in 0..rounds {
            for n in (0..self.macs.len()).filter(|n| self.away != Some(*n)) {
                self.macs[n].cycles(1);
            }
        }
    }

    fn act(&self, n: usize, action: Action) {
        let m = &self.macs[n];
        let before = m.store.snapshot();
        m.store.dispatch(action).unwrap();
        m.engine.note_pin_choices(&before, &m.store.snapshot());
    }

    fn windows(&self, n: usize) -> Vec<WindowId> {
        let s = self.macs[n].store.snapshot();
        let windows = s.windows.values();
        let work = windows.filter(|w| w.profile_id == self.work[n]);
        work.map(|w| w.id.clone()).collect()
    }

    fn show(&self, n: usize) {
        open_win(
            &self.macs[n].store,
            &self.work[n],
            Some("https://work.example/"),
        );
    }

    fn hide(&self, n: usize) {
        for window in self.windows(n) {
            self.act(n, Action::CloseWindow { window });
        }
        let s = self.macs[n].store.snapshot();
        let mut tabs = s.tabs.values();
        assert!(
            tabs.all(|t| t.profile_id != self.work[n]),
            "no window shows Work"
        );
    }

    fn pinned_tab(&self, n: usize, page: &str) -> TabId {
        let s = self.macs[n].store.snapshot();
        let members = pinned_members(&s);
        let mine = s.tabs.values().filter(|t| t.profile_id == self.work[n]);
        let mut pins = mine.filter(|t| t.pin.is_some() || members.contains(&t.id));
        pins.find(|t| t.pin_home() == page).expect(page).id.clone()
    }

    fn pin(&self, n: usize, page: &str, kind: &str) {
        let window = self.windows(n)[0].clone();
        let tab = NewTab {
            url: Some(page.into()),
            ..NewTab::default()
        };
        let made = self.macs[n].store.dispatch(Action::NewTab { window, tab });
        let tab = made.unwrap().tab.unwrap();
        self.act(n, pin_as(tab, kind));
    }

    fn unpin(&self, n: usize, page: &str) {
        let tab = self.pinned_tab(n, page);
        let member = self.macs[n].store.snapshot().tabs[&tab].pin.is_none();
        let remove = |tabs| Action::RemoveFromGroups { tabs };
        self.act(
            n,
            if member {
                remove(vec![tab])
            } else {
                Action::SetPin { tab, pin: None }
            },
        );
    }

    fn pins(&self, n: usize) -> BTreeMap<String, usize> {
        let s = self.macs[n].store.snapshot();
        let members = pinned_members(&s);
        let mine = s.tabs.values().filter(|t| t.profile_id == self.work[n]);
        let pins = mine.filter(|t| t.pin.is_some() || members.contains(&t.id));
        let mut found: Vec<String> = pins.map(|t| t.pin_home().to_owned()).collect();
        let aside = s.persisted.parked_pins.get(&self.work[n]).into_iter();
        for t in aside.flat_map(|park| &park.tabs) {
            let home = t.snapshot.pinned_url.as_ref();
            found.push(home.unwrap_or(&t.snapshot.url).clone());
        }
        let mut out = BTreeMap::new();
        for page in found {
            *out.entry(page).or_default() += 1;
        }
        out
    }

    fn restart(&mut self, n: usize) {
        let m = &mut self.macs[n];
        let Value::Object(doc) = m.store.snapshot().to_session_value() else {
            panic!("the session is no object");
        };
        let (data, _) = session_from_doc(doc, LoadOptions::default());
        let state = BrowserState::from_session(data, 1_795_000_500_000);
        let ids = IdGen::with_launch(format!("again-{}", uuid::Uuid::new_v4().simple()));
        m.engine.shutdown();
        m.store = Arc::new(BrowserStore::in_memory(state, ids));
        m.engine = open_engine(m.data.path(), m.store.clone(), &m.name);
    }

    fn files(&self) -> HashSet<std::path::PathBuf> {
        folder_files(self.folder.path()).into_iter().collect()
    }

    fn settles_on(&mut self, pages: &[&str], case: &str) {
        self.sync(6);
        let check = |all: &Macs, when: &str| {
            for n in 0..all.macs.len() {
                assert_eq!(all.pins(n), once(pages), "{case}, {when}, computer {n}");
            }
        };
        check(self, "synced");
        let known = self.files();
        self.sync(3);
        assert_eq!(self.files(), known, "{case}: nothing more is sent");
        for n in 0..self.macs.len() {
            self.restart(n);
        }
        self.sync(3);
        check(self, "after a restart");
    }
}

fn pin_as(tab: TabId, kind: &str) -> Action {
    match kind {
        "folder" => Action::GroupTabs {
            tabs: vec![tab],
            name: "Folder".into(),
            pinned: true,
        },
        "row" => Action::SetPin {
            tab,
            pin: Some(TabPin::Row),
        },
        _ => Action::SetPin {
            tab,
            pin: Some(TabPin::TILE),
        },
    }
}

fn once(pages: &[&str]) -> BTreeMap<String, usize> {
    pages.iter().map(|page| ((*page).to_owned(), 1)).collect()
}

#[test]
fn the_last_pin_of_a_profile_without_a_window_can_be_unpinned_on_another_computer() {
    for kind in KINDS {
        for (pages, stay) in [(1, 0), (3, 0), (3, 1)] {
            for at_once in [true, false] {
                let mut all = Macs::new(kind, &PAGES[..pages], &[false, true]);
                for page in &PAGES[stay..pages] {
                    all.unpin(0, page);
                    if !at_once {
                        all.sync(2);
                    }
                }
                let case = format!("{kind}, {pages} pins, {stay} stay, at once {at_once}");
                all.settles_on(&PAGES[..stay], &case);
                all.show(1);
                all.settles_on(&PAGES[..stay], &format!("{case}, with a window again"));
                let s = all.macs[1].store.snapshot();
                let mut folders = s.groups.values().filter(|g| g.pinned);
                assert!(
                    stay > 0 || folders.next().is_none(),
                    "{case}: no empty folder"
                );
            }
        }
    }
}

#[test]
fn an_unpinned_shared_top_app_goes_from_a_profile_the_other_computer_does_not_show() {
    for pages in [1, 2] {
        for from_work in [false, true] {
            let all = Macs::new("Top App", &[], &[false, true]);
            for n in 0..2 {
                let (profile, with) = (all.work[n].clone(), default_profile());
                all.act(n, Action::ShareProfileData { profile, with });
                for profile in [default_profile(), all.work[n].clone()] {
                    let patch = ProfilePatch {
                        share_top_apps: Some(true),
                        ..ProfilePatch::default()
                    };
                    all.act(n, Action::UpdateProfile { profile, patch });
                }
            }
            for page in &PAGES[..pages] {
                all.pin(0, page, "Top App");
            }
            all.sync(6);
            let personal = |n: usize| {
                let s = all.macs[n].store.snapshot();
                let mine = s
                    .tabs
                    .values()
                    .filter(|t| t.profile_id == default_profile());
                mine.filter(|t| t.pin.is_some()).count()
            };
            for n in 0..2 {
                assert_eq!((all.pins(n), personal(n)), (once(&PAGES[..pages]), pages));
            }
            for page in &PAGES[..pages] {
                let s = all.macs[0].store.snapshot();
                let mut copies = s.tabs.values().filter(|t| t.pin_home() == *page);
                let tab = copies.find(|t| (t.profile_id == all.work[0]) == from_work);
                let tab = tab.expect("a copy in each profile").id.clone();
                all.act(0, Action::SetPin { tab, pin: None });
            }
            all.sync(6);
            for n in 0..2 {
                let left = (all.pins(n), personal(n));
                assert_eq!(left, (once(&[]), 0), "{pages}, in Work {from_work}, {n}");
            }
        }
    }
}

fn check_pin_stays_when_last_one_changes(kind: &str) {
    let changes = [
        "nothing",
        "another one is pinned",
        "pinned again",
        "another kind",
        "into a new folder",
        "renamed",
        "another address",
    ];
    for change in changes {
        for arrives in ["whole", "late", "half first"] {
            let case = format!("{kind}, {change}, {arrives}");
            let mut all = Macs::new(kind, &PAGES[..1], &[false, true]);
            let (tab, known) = (all.pinned_tab(0, PAGES[0]), all.files());
            let mut want = vec![PAGES[0]];
            match change {
                "another one is pinned" => {
                    all.unpin(0, PAGES[0]);
                    all.pin(0, PAGES[1], kind);
                    want = vec![PAGES[1]];
                }
                "pinned again" => {
                    all.unpin(0, PAGES[0]);
                    all.macs[0].cycles(1);
                    all.act(0, pin_as(tab, kind));
                }
                "another kind" => {
                    let other = if kind == "row" { "Top App" } else { "row" };
                    all.act(0, pin_as(tab, other));
                }
                "into a new folder" => {
                    all.pin(0, PAGES[3], "folder");
                    let s = all.macs[0].store.snapshot();
                    let new = all.pinned_tab(0, PAGES[3]);
                    let mut folders = s.groups.values();
                    let folder = folders.find(|g| g.tab_ids.contains(&new));
                    let group = folder.expect("the folder").id.clone();
                    let tabs = vec![tab];
                    all.act(0, Action::DropIntoGroup { group, tabs });
                    want.push(PAGES[3]);
                }
                "renamed" => {
                    let title = Some("Name".into());
                    all.act(0, Action::RenameTab { tab, title });
                }
                "another address" => {
                    want = vec![PAGES[2]];
                    let url = Some(PAGES[2].into());
                    all.act(0, Action::SetPinnedUrl { tab, url });
                }
                _ => {}
            }
            all.macs[0].cycles(1);
            let sent: Vec<_> = all.files().difference(&known).cloned().collect();
            for file in sent.iter().filter(|_| arrives != "whole") {
                let bytes = std::fs::read(file).unwrap();
                if arrives == "late" {
                    std::fs::remove_file(file).unwrap();
                } else {
                    std::fs::write(file, &bytes[..bytes.len() / 2]).unwrap();
                }
                all.macs[1].cycles(2);
                let held = !all.pins(1).is_empty();
                assert!(held || change == "pinned again", "{case}: meanwhile");
                std::fs::write(file, bytes).unwrap();
            }
            all.settles_on(&want, &case);
        }
    }
}

macro_rules! last_pin_change_tests {
    ($($name:ident: $kind:literal,)+) => {
        $(
            #[test]
            fn $name() {
                check_pin_stays_when_last_one_changes($kind);
            }
        )+

        #[test]
        fn the_last_pin_change_tests_cover_every_kind() {
            assert_eq!([$($kind),+], KINDS);
        }
    };
}

last_pin_change_tests! {
    a_pin_stays_when_the_last_top_app_of_a_profile_without_a_window_changes: "Top App",
    a_pin_stays_when_the_last_row_of_a_profile_without_a_window_changes: "row",
    a_pin_stays_when_the_last_folder_of_a_profile_without_a_window_changes: "folder",
}

#[test]
fn a_computer_joins_with_its_last_pin_set_aside_while_files_are_missing() {
    for own in [PAGES[0], PAGES[1]] {
        for arrives in ["late", "half first"] {
            let (mut nth, mut files) = (0, 1);
            while nth < files {
                let mut all = Macs::new("Top App", &PAGES[..1], &[false]);
                let m = mac("pc-joins");
                all.work.push(create_profile(&m.store, "Work"));
                all.macs.push(m);
                all.show(1);
                all.pin(1, own, "Top App");
                open_win(
                    &all.macs[1].store,
                    &default_profile(),
                    Some("https://front.example/"),
                );
                all.hide(1);
                let mut sent: Vec<_> = all.files().into_iter().collect();
                sent.sort();
                files = sent.len();
                let bytes = std::fs::read(&sent[nth]).unwrap();
                if arrives == "late" {
                    std::fs::remove_file(&sent[nth]).unwrap();
                } else {
                    std::fs::write(&sent[nth], &bytes[..bytes.len() / 2]).unwrap();
                }
                let (path, words) = (pstr(all.folder.path()), all.macs[0].words());
                let joined = all.macs[1].engine.enter_phrase(&path, &words).is_ok();
                all.macs[1].cycles(2);
                let case = format!("own {own}, file {nth} of {files} {arrives}");
                assert!(all.pins(1).contains_key(own), "{case}: its own pin stays");
                std::fs::write(&sent[nth], bytes).unwrap();
                if !joined {
                    all.macs[1].engine.enter_phrase(&path, &words).unwrap();
                }
                let both = if own == PAGES[0] {
                    &PAGES[..1]
                } else {
                    &PAGES[..2]
                };
                all.settles_on(both, &case);
                nth += 1;
            }
        }
    }
}

#[test]
fn a_computer_that_was_offline_does_not_bring_the_last_pin_back() {
    for kind in KINDS {
        for hidden in [[false, true, false], [false, true, true]] {
            for pins_another in [false, true] {
                let mut all = Macs::new(kind, &PAGES[..1], &hidden);
                all.away = Some(2);
                all.unpin(0, PAGES[0]);
                all.sync(4);
                if pins_another {
                    if hidden[2] {
                        all.show(2);
                    }
                    all.pin(2, PAGES[3], kind);
                }
                all.away = None;
                let want = if pins_another { &PAGES[3..] } else { &[] };
                all.settles_on(want, &format!("{kind}, {hidden:?}, {pins_another}"));
            }
        }
    }
}

#[test]
fn the_other_half_of_a_split_opens_again_when_its_partner_was_unpinned_elsewhere() {
    let mut all = Macs::new("row", &PAGES[..2], &[false, false]);
    let tabs = vec![all.pinned_tab(1, PAGES[0]), all.pinned_tab(1, PAGES[1])];
    let orientation = Orientation::Horizontal;
    all.act(1, Action::SplitTabs { tabs, orientation });
    assert_eq!(all.macs[1].store.snapshot().splits.len(), 1);
    all.hide(1);
    all.sync(3);
    all.unpin(0, PAGES[0]);
    all.settles_on(&PAGES[1..2], "one half unpinned");
    all.show(1);
    let tab = all.pinned_tab(1, PAGES[1]);
    all.act(1, Action::ActivateTab { tab: tab.clone() });
    let s = all.macs[1].store.snapshot();
    assert!(s.splits.is_empty(), "no split with one half");
    assert_eq!(s.windows[&s.tabs[&tab].window_id].active_tab(), Some(&tab));
    all.settles_on(&PAGES[1..2], "with a window again");
}

#[test]
fn a_window_with_nothing_but_pins_keeps_its_tabs_when_they_are_unpinned_elsewhere() {
    for kind in KINDS {
        let all = Macs::new(kind, &PAGES[..2], &[false, false]);
        let (window, pins) = (all.windows(1)[0].clone(), PAGES[..2].iter());
        let pins: HashSet<TabId> = pins.map(|page| all.pinned_tab(1, page)).collect();
        let tabs = |all: &Macs| {
            let s = all.macs[1].store.snapshot();
            s.windows[&window]
                .tab_ids
                .iter()
                .cloned()
                .collect::<HashSet<_>>()
        };
        let awake = all.pinned_tab(1, PAGES[0]);
        all.act(1, Action::ActivateTab { tab: awake.clone() });
        let update = PageUpdate {
            url: Some(PAGES[0].into()),
            ..PageUpdate::default()
        };
        all.act(1, Action::UpdatePage { tab: awake, update });
        let others = tabs(&all).difference(&pins).cloned().collect();
        let (tabs_to_close, last_closes_window) = (others, false);
        all.act(
            1,
            Action::CloseTabs {
                tabs: tabs_to_close,
                last_closes_window,
            },
        );
        all.sync(3);
        assert_eq!(tabs(&all), pins, "{kind}: only the pins are left");
        for page in &PAGES[..2] {
            all.unpin(0, page);
        }
        all.sync(6);
        assert_eq!(all.pins(1), once(&[]), "{kind}");
        assert_eq!(tabs(&all), pins, "{kind}: both pages are open tabs now");
    }
}
