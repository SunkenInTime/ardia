use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ardia_state::actions::{Action, GroupPatch, NewTab, PageUpdate, ProfilePatch};
use ardia_state::groups::pinned_group_members;
use ardia_state::model::TabPin;
use ardia_state::tabs::Tab;
use ardia_state::{BrowserState, ProfileId, TabId, WindowId};

use super::open_tabs::closed_open_tabs;
use crate::rebase_tests::{create_profile, default_profile};
use crate::tests::{Mac, mac, open_win, pstr, tmp};

const MAIL: &str = "https://mail.example/";
const OTHER: &str = "https://other.example/";

fn edit(m: &Mac, action: Action) {
    let before = m.store.snapshot();
    let _ = m.store.dispatch(action);
    let after = m.store.snapshot();
    m.engine.note_pin_choices(&before, &after);
    let closes = closed_open_tabs(&before, &after, false);
    m.engine.record_open_tab_closes(&closes);
}

fn open(m: &Mac, window: &WindowId, url: &str) -> TabId {
    let tab = NewTab {
        url: Some(url.into()),
        ..NewTab::default()
    };
    let window = window.clone();
    let made = m.store.dispatch(Action::NewTab { window, tab }).unwrap();
    made.tab.unwrap()
}

fn sync_open_tabs(m: &Mac) {
    let profile = default_profile();
    let patch = ProfilePatch {
        sync_tabs: Some(true),
        ..ProfilePatch::default()
    };
    edit(m, Action::UpdateProfile { profile, patch });
    assert!(m.engine.set_open_tabs_synced(&default_profile(), true));
}

fn join(folder: &std::path::Path, first: &Mac, others: &[&Mac]) {
    let path = pstr(folder);
    first.engine.turn_on(&path).unwrap();
    first.cycles(2);
    for m in others {
        m.engine.enter_phrase(&path, &first.words()).unwrap();
        m.cycles(2);
    }
}

fn settle(macs: &[&Mac]) {
    for _ in 0..4 {
        for m in macs {
            m.cycles(1);
        }
    }
}

fn pages(s: &BrowserState) -> BTreeMap<String, Vec<String>> {
    let members = pinned_group_members(&s.groups);
    let mut pages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for t in s.tabs.values() {
        let open = t.pin.is_none() && !members.contains(&t.id) && t.url.starts_with("https");
        if open && t.profile_id == default_profile() {
            pages
                .entry(t.pin_key().to_owned())
                .or_default()
                .push(t.url.clone());
        }
    }
    pages
}

type Holder<'a> = (bool, &'a str, Option<&'a str>);

fn shared_keys(s: &BrowserState) -> Vec<String> {
    let members = pinned_group_members(&s.groups);
    let mut holders: BTreeMap<(&str, &str, &str), Vec<Holder>> = BTreeMap::new();
    for t in s.tabs.values() {
        let pinned = t.pin.is_some() || members.contains(&t.id);
        let home = t.pinned_url.as_deref().filter(|_| pinned);
        let key = ("tab", t.profile_id.as_str(), t.pin_key());
        let holder = (pinned, t.window_id.as_str(), home);
        holders.entry(key).or_default().push(holder);
    }
    for g in s.groups.values() {
        let key = ("group", g.profile_id.as_str(), g.pin_key());
        let holder = (g.pinned, g.window_id.as_str(), Some(g.name.as_str()));
        holders.entry(key).or_default().push(holder);
    }
    holders.retain(|_, holders| {
        let windows: BTreeSet<&str> = holders.iter().map(|(_, window, _)| *window).collect();
        let homes: BTreeSet<&str> = holders.iter().filter_map(|(.., home)| *home).collect();
        let copies = holders.iter().all(|(pinned, ..)| *pinned)
            && windows.len() == holders.len()
            && homes.len() < 2;
        holders.len() > 1 && !copies
    });
    let shown = |(key, holders)| format!("{key:?} {holders:?}");
    holders.into_iter().map(shown).collect()
}

#[test]
fn the_check_tells_copies_of_one_pin_from_two_pins_with_one_key() {
    let m = mac("pc-check");
    let window = open_win(&m.store, &default_profile(), Some(OTHER));
    let pin = |url: &str| {
        let tab = open(&m, &window, url);
        let pin = Some(TabPin::Row);
        edit(
            &m,
            Action::SetPin {
                tab: tab.clone(),
                pin,
            },
        );
        tab
    };
    let (mail, other) = (pin(MAIL), pin("https://news.example/"));
    open_win(&m.store, &default_profile(), Some(OTHER));
    let mut s = (*m.store.snapshot()).clone();
    assert_eq!(shared_keys(&s), Vec::<String>::new(), "copies are fine");
    let of_mail = |t: &&Arc<Tab>| t.window_id != window && t.pin_key() == mail.as_str();
    let copy = s.tabs.values().find(of_mail).unwrap().id.clone();
    let mut two = s.clone();
    let tabs = Arc::make_mut(&mut two.tabs);
    Arc::make_mut(tabs.get_mut(&other).unwrap()).pin_key = Some(mail.to_string());
    assert_eq!(shared_keys(&two).len(), 1, "two pins in one window");
    let tabs = Arc::make_mut(&mut s.tabs);
    let copy = Arc::make_mut(tabs.get_mut(&copy).unwrap());
    copy.pinned_url = Some("https://news.example/".into());
    assert_eq!(shared_keys(&s).len(), 1, "two addresses");
}

#[test]
fn closing_one_page_elsewhere_leaves_the_other_whichever_window_unpinned_it() {
    for from in [0, 1] {
        let (folder, a, b) = (tmp(), mac("pc-a"), mac("pc-b"));
        let first = open_win(&a.store, &default_profile(), Some(OTHER));
        let mail = open(&a, &first, MAIL);
        let pin = Some(TabPin::Row);
        let tab = mail.clone();
        edit(&a, Action::SetPin { tab, pin });
        let second = open_win(&a.store, &default_profile(), Some(OTHER));
        let s = a.store.snapshot();
        let copy = s
            .tabs
            .values()
            .find(|t| t.window_id == second && t.pin_key() == mail.as_str());
        let copies = [mail.clone(), copy.unwrap().id.clone()];
        for tab in copies.clone() {
            edit(&a, Action::ActivateTab { tab });
        }
        open_win(&b.store, &default_profile(), Some(OTHER));
        join(folder.path(), &a, &[&b]);
        sync_open_tabs(&a);
        settle(&[&b, &a]);
        assert!(b.store.snapshot().profiles[&default_profile()].sync_tabs);
        let tab = copies[from].clone();
        edit(&a, Action::SetPin { tab, pin: None });
        edit(
            &a,
            Action::UpdatePage {
                tab: copies[1].clone(),
                update: PageUpdate {
                    url: Some("https://moved.example/".into()),
                    ..PageUpdate::default()
                },
            },
        );
        settle(&[&a, &b]);
        let there = pages(&b.store.snapshot());
        let of = |url: &str| there.iter().find(|(_, urls)| urls.iter().any(|u| u == url));
        let moved = of("https://moved.example/").map(|(key, _)| key);
        let moved = moved.unwrap_or_else(|| panic!("{from}: {there:?}"));
        assert!(
            of(MAIL).is_some_and(|(key, _)| key != moved),
            "{from}: {there:?}"
        );
        let s = b.store.snapshot();
        let tabs = s.tabs.values().filter(|t| t.pin_key() == moved);
        let tabs = tabs.map(|t| t.id.clone()).collect();
        edit(
            &b,
            Action::CloseTabs {
                tabs,
                last_closes_window: false,
            },
        );
        settle(&[&b, &a]);
        let s = a.store.snapshot();
        assert!(
            !s.tabs.contains_key(&copies[1]),
            "{from}: it closed on both"
        );
        assert!(s.tabs.contains_key(&copies[0]), "{from}: the other stays");
    }
}

#[test]
fn a_pin_that_comes_back_next_to_its_page_gets_a_key_of_its_own_everywhere() {
    let (folder, a, c) = (tmp(), mac("pc-a"), mac("pc-c"));
    let window = open_win(&a.store, &default_profile(), Some(OTHER));
    let mail = open(&a, &window, MAIL);
    let pin = Some(TabPin::Row);
    let tab = mail.clone();
    edit(&a, Action::SetPin { tab, pin });
    edit(&a, Action::ActivateTab { tab: mail.clone() });
    open_win(&c.store, &default_profile(), Some(OTHER));
    let work = create_profile(&c.store, "Work");
    join(folder.path(), &a, &[&c]);
    settle(&[&c, &a]);
    let s = c.store.snapshot();
    let there = s
        .tabs
        .values()
        .find(|t| t.pin.is_some() && t.pin_key() == mail.as_str());
    let there = there.unwrap().id.clone();
    let go = |profile: &ProfileId| {
        edit(
            &c,
            Action::MoveTabsToProfile {
                tabs: vec![there.clone()],
                profile: profile.clone(),
                before: None,
                background: false,
            },
        );
    };
    go(&work);
    sync_open_tabs(&c);
    settle(&[&c, &a]);
    let arrived = pages(&c.store.snapshot());
    assert!(arrived.contains_key(mail.as_str()), "{arrived:?}");
    go(&default_profile());
    assert_eq!(shared_keys(&c.store.snapshot()), Vec::<String>::new());
    settle(&[&c, &a]);
    for m in [&a, &c] {
        let s = m.store.snapshot();
        assert_eq!(shared_keys(&s), Vec::<String>::new());
        assert!(
            pages(&s).contains_key(mail.as_str()),
            "the open page keeps its key"
        );
        let pins: BTreeSet<&str> = s
            .tabs
            .values()
            .filter(|t| t.pin.is_some() && t.pin_home() == MAIL)
            .map(|t| t.pin_key())
            .collect();
        assert_eq!(pins.len(), 1);
        assert!(!pins.contains(mail.as_str()));
    }
}

struct Steps(u64);

impl Steps {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % below as u64).unwrap()
    }
}

fn step(m: &Mac, steps: &mut Steps) -> String {
    let s = m.store.snapshot();
    let tabs: Vec<TabId> = s.tabs.keys().cloned().collect();
    let tab = tabs[steps.next(tabs.len())].clone();
    let groups: Vec<_> = s.groups.keys().cloned().collect();
    let group = (!groups.is_empty()).then(|| groups[steps.next(groups.len())].clone());
    let windows: Vec<_> = s.windows.keys().cloned().collect();
    let window = windows[steps.next(windows.len())].clone();
    let profiles: Vec<_> = s.profiles.keys().cloned().collect();
    let profile = profiles[steps.next(profiles.len())].clone();
    let action = match (steps.next(12), group) {
        (0, _) => Action::SetPin {
            tab,
            pin: Some(TabPin::Row),
        },
        (1 | 2, _) => Action::SetPin { tab, pin: None },
        (3, _) => Action::ActivateTab { tab },
        (4 | 5, _) => Action::MoveTabsToProfile {
            tabs: vec![tab],
            profile,
            before: None,
            background: false,
        },
        (6, None) => Action::GroupTabs {
            tabs: vec![tab],
            name: "Work".into(),
            pinned: true,
        },
        (6, Some(group)) => Action::UpdateGroup {
            patch: GroupPatch {
                pinned: Some(!s.groups[&group].pinned),
                ..GroupPatch::default()
            },
            group,
        },
        (7, Some(group)) => Action::Ungroup { group },
        (8, Some(group)) => Action::MoveGroupToWindow { group, window },
        (9, Some(group)) => Action::AddToGroup {
            group,
            tabs: vec![tab],
        },
        (10, _) if s.tabs.len() > 4 => Action::CloseTabs {
            tabs: vec![tab],
            last_closes_window: false,
        },
        _ => Action::NewTab {
            window,
            tab: NewTab {
                url: Some(format!("https://page-{}.example/", steps.next(1000))),
                ..NewTab::default()
            },
        },
    };
    let shown = format!("{}: {action:?}", m.name);
    edit(m, action);
    shown
}

#[test]
fn no_steps_on_synced_computers_leave_two_entries_with_one_key() {
    let mut broken = Vec::new();
    for seed in 1..=60u64 {
        let mut steps = Steps(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let (folder, macs) = (tmp(), [mac("pc-a"), mac("pc-b"), mac("pc-c")]);
        for m in &macs {
            let window = open_win(&m.store, &default_profile(), Some(OTHER));
            create_profile(&m.store, "Side");
            open(m, &window, MAIL);
            open_win(&m.store, &default_profile(), Some(OTHER));
        }
        join(folder.path(), &macs[0], &[&macs[1], &macs[2]]);
        sync_open_tabs(&macs[0]);
        settle(&[&macs[0], &macs[1], &macs[2]]);
        let mut done = Vec::new();
        'steps: for _ in 0..30 {
            let m = &macs[steps.next(3)];
            if steps.next(3) == 0 {
                m.cycles(1);
                done.push(format!("{}: sync", m.name));
            } else {
                done.push(step(m, &mut steps));
            }
            for m in &macs {
                let shared = shared_keys(&m.store.snapshot());
                if !shared.is_empty() {
                    let last = done[done.len().saturating_sub(4)..].join("\n    ");
                    broken.push(format!("seed {seed} on {}: {shared:?}\n    {last}", m.name));
                    break 'steps;
                }
            }
        }
    }
    assert!(
        broken.is_empty(),
        "{} broken\n{}",
        broken.len(),
        broken.join("\n")
    );
}
