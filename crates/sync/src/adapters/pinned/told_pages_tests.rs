use std::collections::{HashSet, VecDeque};

use serde_json::json;
use state::actions::Action;
use state::model::{TabPage, TabPin};
use state::persistence::session::{LoadOptions, SessionData};
use state::sync_engine::scope::{Adapter, ApplyRecords, ScopeState};
use state::sync_engine::{IndexMap, IndexSet};
use state::windows::WindowKind;
use state::{BrowserState, BrowserStore, ProfileId, TabId};

use super::super::open_tabs::{OPEN_TAB, apply_open_tabs};
use super::super::{PIN_TAB, PinnedAdapter, main_windows, tab_mut};
use super::{Next, Page, Sent, TITLE_REST_MS, Told, forget_pages_sync_wrote, with_told};
use crate::adapters::data_engine::fake;

const DEVICES: usize = 3;
const CHANGES: usize = 2;

type Look = (u8, u8);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Device {
    copy: bool,
    here: Look,
    base: Look,
    told: Option<Told>,
    looked_at: Option<(bool, u8)>,
    loaded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct World {
    devices: Vec<Device>,
    record: Look,
    now: i64,
    changes: usize,
}

fn sent(copy: bool, look: Look) -> Sent {
    (copy.to_string(), page(look))
}

fn page((url, title): Look) -> Page {
    Page {
        url: url.to_string(),
        title: title.to_string(),
    }
}

impl World {
    fn new() -> World {
        let device = |i: usize| Device {
            copy: false,
            here: (0, i as u8),
            base: (0, 0),
            told: None,
            looked_at: None,
            loaded: true,
        };
        World {
            devices: (0..DEVICES).map(device).collect(),
            record: (0, 0),
            now: 0,
            changes: 0,
        }
    }

    fn cycle(&mut self, i: usize) -> usize {
        let device = &mut self.devices[i];
        let (here, shared) = (sent(device.copy, device.here), page(device.base));
        let next = Told::look(device.told.as_mut(), &here, &shared, self.now);
        let navigated = device
            .looked_at
            .is_none_or(|at| at != (device.copy, device.here.0));
        assert!(
            !navigated || here.1.url == shared.url || next == Next::Goes,
            "a page opened here since the last look was held back: {self:?}"
        );
        assert!(
            navigated || next != Next::Goes || here.1.url == shared.url || device.told.is_none(),
            "a new title alone replaced the page another Mac opened: {self:?}"
        );
        let device = &mut self.devices[i];
        device.looked_at = Some((device.copy, device.here.0));
        match next {
            Next::Agreed => device.told = Some(Told::after(device.told.as_ref(), here, None)),
            Next::Held | Next::Rests => {}
            Next::Goes => {
                device.told = Some(Told::after(device.told.as_ref(), here, Some(self.now)));
                self.record = device.here;
            }
        }
        device.base = self.record;
        if !device.loaded && device.here != self.record {
            device.here = self.record;
            device.told = None;
            device.looked_at = Some((device.copy, device.here.0));
        }
        usize::from(next == Next::Goes)
    }

    fn same_as(mut self) -> World {
        for device in &mut self.devices {
            if let Some(at) = device.told.as_mut().and_then(|t| t.titled_at.as_mut()) {
                *at = (*at - self.now).max(-TITLE_REST_MS);
            }
        }
        self.now = 0;
        self.devices.sort_by_cached_key(|d| format!("{d:?}"));
        self
    }

    fn after(&self) -> Vec<World> {
        let mut out = Vec::new();
        let mut step = |f: &dyn Fn(&mut World)| {
            let mut next = self.clone();
            f(&mut next);
            out.push(next);
        };
        for i in 0..DEVICES {
            step(&|w| {
                w.cycle(i);
            });
            if self.devices[i].loaded {
                step(&|w| w.devices[i].loaded = false);
            }
            if self.changes < CHANGES {
                for (copy, look) in [false, true]
                    .into_iter()
                    .flat_map(|copy| [(0, 0), (0, 1), (1, 0), (1, 1)].map(|look| (copy, look)))
                {
                    if (copy, look) != (self.devices[i].copy, self.devices[i].here) {
                        step(&|w| {
                            w.devices[i].copy = copy;
                            w.devices[i].here = look;
                            w.devices[i].loaded = true;
                            w.changes += 1;
                        });
                    }
                }
            }
        }
        step(&|w| w.now += TITLE_REST_MS / 2);
        out
    }

    fn idle_sends(&mut self, rounds: usize) -> usize {
        let mut sends = 0;
        for _ in 0..rounds {
            self.now += TITLE_REST_MS;
            for i in 0..DEVICES {
                sends += self.cycle(i);
            }
        }
        sends
    }
}

#[test]
fn every_order_of_visits_and_syncs_ends_with_all_macs_quiet() {
    let first = World::new().same_as();
    let mut seen = HashSet::from([first.clone()]);
    let mut queue = VecDeque::from([first]);
    while let Some(world) = queue.pop_front() {
        let mut idle = world.clone();
        let sends = idle.idle_sends(3);
        assert!(
            sends <= DEVICES,
            "one Mac wrote twice while idle: {world:?}"
        );
        assert_eq!(idle.idle_sends(3), 0, "idle Macs keep writing: {world:?}");
        for next in world.after() {
            let next = next.same_as();
            if !seen.contains(&next) {
                seen.insert(next.clone());
                queue.push_back(next);
            }
        }
    }
    eprintln!("{} states", seen.len());
    assert!(seen.len() > 10_000, "{} states", seen.len());
}

#[test]
fn a_title_that_keeps_changing_goes_out_once_per_rest() {
    let mut world = World::new();
    world.cycle(0);
    let mut sent = 0;
    for minute in 0..60 {
        world.now = minute * 60_000;
        world.devices[0].here.1 = (minute % 2) as u8 + 5;
        sent += world.cycle(0);
    }
    assert!((5..=7).contains(&sent), "{sent} titles went out in an hour");
}

#[test]
fn only_a_page_sync_wrote_to_the_copy_that_is_sent_is_forgotten() {
    let (cx, _) = fake::context(
        BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 0),
        "AAAA",
    );
    let profile = ProfileId::new("default");
    let store = cx.host.store().clone();
    for _ in 0..2 {
        let act = Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(profile.clone()),
            url: Some("https://chat.example/".into()),
            frame: None,
        };
        store.dispatch(act).unwrap();
    }
    let mut before = (*store.snapshot()).clone();
    let copies: Vec<TabId> = main_windows(&before)
        .iter()
        .map(|w| w.tab_ids[0].clone())
        .collect();
    let key = before.tabs[&copies[0]].pin_key().to_owned();
    tab_mut(&mut before, copies[1].as_str()).unwrap().pin_key = Some(key.clone());
    let record = format!("{OPEN_TAB}{key}");
    let told = Told::after(None, sent(false, (0, 0)), None);
    with_told(&cx, &profile, OPEN_TAB, |all| {
        all.insert(record.clone(), told)
    });
    let mut remembered = Vec::new();
    for copy in [&copies[1], &copies[0]] {
        let mut after = before.clone();
        tab_mut(&mut after, copy.as_str()).unwrap().title = "from sync".into();
        let wrote = Some((before.clone(), after));
        forget_pages_sync_wrote(&cx, &profile, OPEN_TAB, wrote);
        remembered.push(with_told(&cx, &profile, OPEN_TAB, |all| {
            all.contains_key(&record)
        }));
    }
    assert_eq!(remembered, [true, false]);
}

#[test]
fn a_change_from_sync_that_never_got_installed_forgets_nothing() {
    let (cx, _) = fake::context(
        BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 0),
        "AAAA",
    );
    let profile = ProfileId::new("default");
    let store = cx.host.store().clone();
    let url = "https://chat.example/";
    let act = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(profile.clone()),
        url: Some(url.into()),
        frame: None,
    };
    let window = store.dispatch(act).unwrap().window.unwrap();
    let mut state = (*store.snapshot()).clone();
    let id = state.windows[&window].tab_ids[0].clone();
    let tab = tab_mut(&mut state, id.as_str()).unwrap();
    tab.page = TabPage::IDLE;
    let record = format!("{OPEN_TAB}{}", tab.pin_key());
    store.replace(state);
    let told = Told::after(None, sent(false, (0, 0)), None);
    with_told(&cx, &profile, OPEN_TAB, |all| {
        all.insert(record.clone(), told)
    });
    let value = json!({ "u": url, "t": "from sync", "pos": "l", "g": null, "a": 0 });
    let visible = IndexMap::from_iter([(record.clone(), value)]);
    let changed = IndexSet::from_iter([record.clone()]);
    let apply = || {
        let landed = apply_open_tabs(&cx, &profile, &visible, &changed, &HashSet::new(), 1);
        let kept = with_told(&cx, &profile, OPEN_TAB, |all| all.contains_key(&record));
        let title = store.snapshot().tabs[&id].title.clone();
        (landed, kept, title)
    };
    let edited = id.clone();
    *cx.host.before_install.lock() = Some(Box::new(move |store: &BrowserStore| {
        let mut next = (*store.snapshot()).clone();
        tab_mut(&mut next, edited.as_str()).unwrap().last_active_at += 1;
        store.replace(next);
    }));
    assert_eq!(apply(), (false, true, String::new()));
    *cx.host.before_install.lock() = None;
    assert_eq!(apply(), (true, false, "from sync".to_owned()));
}

#[test]
fn a_title_that_changes_here_while_sync_edits_a_pin_forgets_nothing() {
    let (cx, _) = fake::context(
        BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 0),
        "AAAA",
    );
    let profile = ProfileId::new("default");
    let store = cx.host.store().clone();
    let url = "https://chat.example/";
    let act = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(profile.clone()),
        url: Some(url.into()),
        frame: None,
    };
    let window = store.dispatch(act).unwrap().window.unwrap();
    let id = store.snapshot().windows[&window].tab_ids[0].clone();
    let pin = Some(TabPin::TILE);
    let tab = id.clone();
    store.dispatch(Action::SetPin { tab, pin }).unwrap();
    let mut state = (*store.snapshot()).clone();
    let tab = tab_mut(&mut state, id.as_str()).unwrap();
    tab.page = TabPage::LOADED;
    let record = format!("{PIN_TAB}{}", tab.pin_key());
    store.replace(state);
    let told = Told::after(None, sent(false, (0, 0)), None);
    with_told(&cx, &profile, PIN_TAB, |all| {
        all.insert(record.clone(), told)
    });
    let edited = id.clone();
    let mut done = false;
    *cx.host.before_install.lock() = Some(Box::new(move |store: &BrowserStore| {
        if !std::mem::replace(&mut done, true) {
            let mut next = (*store.snapshot()).clone();
            tab_mut(&mut next, edited.as_str()).unwrap().title = "changed here".into();
            store.replace(next);
        }
    }));
    let value =
        json!({ "g": null, "u": url, "t": "Team", "i": null, "ti": "from sync", "pos": "l" });
    let visible = IndexMap::from_iter([(record.clone(), value)]);
    let changed = IndexSet::from_iter([record.clone()]);
    let state = ScopeState::default();
    let records = ApplyRecords::new(&state, 1, 1, true, &|| false);
    let mut adapter = PinnedAdapter { cx, profile };
    assert!(adapter.apply(&visible, &changed, &records));
    let s = store.snapshot();
    let tab = &s.tabs[&id];
    assert_eq!(
        tab.custom_title.as_deref(),
        Some("Team"),
        "sync's name landed"
    );
    assert_eq!(tab.title, "changed here");
    assert!(with_told(&adapter.cx, &adapter.profile, PIN_TAB, |all| all
        .contains_key(&record)));
}

#[test]
fn moving_an_open_tab_keeps_a_title_from_another_computer() {
    let (cx, _) = fake::context(
        BrowserState::from_session(SessionData::fresh(LoadOptions::default()), 0),
        "AAAA",
    );
    let profile = ProfileId::new("default");
    let store = cx.host.store().clone();
    let url = "https://chat.example/";
    let act = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(profile.clone()),
        url: Some(url.into()),
        frame: None,
    };
    let window = store.dispatch(act).unwrap().window.unwrap();
    let mut state = (*store.snapshot()).clone();
    let id = state.windows[&window].tab_ids[0].clone();
    let tab = tab_mut(&mut state, id.as_str()).unwrap();
    tab.title = "Old".into();
    let key = format!("{OPEN_TAB}{}", tab.pin_key());
    let copy = id.to_string();
    store.replace(state);
    let told = Told::after(
        None,
        (
            copy,
            Page {
                url: url.into(),
                title: "Old".into(),
            },
        ),
        None,
    );
    with_told(&cx, &profile, OPEN_TAB, |all| all.insert(key.clone(), told));
    let s = store.snapshot();
    for (from, to) in [
        (json!(null), json!(null)),
        (json!("g1"), json!("g1")),
        (json!("g1"), json!("g2")),
        (json!(null), json!("g2")),
        (json!("g1"), json!(null)),
    ] {
        let was = json!({ "u": url, "t": "From B", "pos": "a", "g": from, "a": 0 });
        let mut values = IndexMap::from_iter([(
            key.clone(),
            json!({ "u": url, "t": "Old", "pos": "b", "g": to, "a": 0 }),
        )]);
        super::hold_told_pages(
            &cx,
            (&s, &profile),
            (OPEN_TAB, "t"),
            &mut values,
            &|k| (k == key).then(|| was.clone()),
            &|_| false,
            1_000,
        );
        assert_eq!(values[&key]["t"], "From B", "{from} -> {to}");
        assert_eq!(values[&key]["g"], to, "{from} -> {to}");
    }
}
