use crate::common::{World, check_invariants, reloaded};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::ids::{TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::splits::SplitSide;

const LEAD: &str = "https://lead.example/";
const HALF: &str = "https://half.example/";
const PAGES: [&str; 4] = [
    "https://lead.example/one",
    "https://lead.example/two",
    "https://half.example/one",
    "https://half.example/two",
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lane {
    Row,
    Folder,
}

struct Shared {
    w: World,
    windows: [WindowId; 2],
    lead: [TabId; 2],
    half: [TabId; 2],
    ordinary: TabId,
    seen: Vec<&'static str>,
}

fn put_in(w: &mut World, tab: &TabId, lane: Lane, name: &str) {
    match lane {
        Lane::Row => drop(w.set_pin(tab, Some(TabPin::Row))),
        Lane::Folder => drop(w.act(Action::GroupTabs {
            tabs: vec![tab.clone()],
            name: name.into(),
            pinned: true,
        })),
    }
}

impl Shared {
    fn split(lead_in: Lane, half_from: Lane, made_in: usize, loaded: bool) -> Shared {
        let mut w = World::new();
        let one = w.open();
        let lead = w.open_tab(&one, LEAD);
        let half = w.open_tab(&one, HALF);
        let beside = w.open_tab(&one, "https://beside.example/");
        w.open_tab(&one, "https://front.example/");
        put_in(&mut w, &lead, lead_in, "Lane");
        put_in(&mut w, &half, half_from, "Docs");
        if half_from == Lane::Folder {
            let group = w.state.group_of(half.as_str()).expect("Docs").id.clone();
            let tabs = vec![beside];
            w.act(Action::AddToGroup { group, tabs });
        }
        let two = w.open();
        let ordinary = w.open_tab(&two, "https://ordinary.example/");
        w.state = reloaded(&w.state, w.now + 1);
        let copy = |w: &World, tab: &TabId| {
            let mut tabs = w.order(&two).into_iter();
            let copy = tabs.find(|t| w.state.tabs[t].pin_key() == tab.as_str());
            copy.expect("window two has the pin")
        };
        let lead = [lead.clone(), copy(&w, &lead)];
        let half = [half.clone(), copy(&w, &half)];
        let mut p = Shared {
            w,
            windows: [one, two],
            lead,
            half,
            ordinary,
            seen: Vec::new(),
        };
        p.show(made_in, p.lead[made_in].clone(), PAGES[made_in]);
        p.w.act(Action::DropIntoSplit {
            tab: p.half[made_in].clone(),
            anchor: p.lead[made_in].clone(),
            side: SplitSide::Right,
        });
        for at in [made_in, 1 - made_in] {
            if loaded || at == made_in {
                p.show(at, p.lead[at].clone(), PAGES[at]);
                p.show(at, p.half[at].clone(), PAGES[2 + at]);
            }
        }
        for lead in &p.lead {
            assert!(p.w.state.split_of(lead.as_str()).is_some());
        }
        let window = p.windows[1].clone();
        p.w.act(Action::FocusWindow { window });
        p
    }

    fn show(&mut self, at: usize, tab: TabId, url: &'static str) {
        self.seen.push(url);
        let window = self.windows[at].clone();
        self.w.act(Action::FocusWindow { window });
        self.w.act(Action::ActivateTab { tab: tab.clone() });
        self.w.act(Action::UpdatePage {
            tab,
            update: PageUpdate {
                url: Some(url.into()),
                loading: Some(false),
                ..PageUpdate::default()
            },
        });
    }

    fn place(&self, tab: &TabId) -> &'static str {
        let Some(now) = self.w.state.tabs.get(tab) else {
            return "gone";
        };
        let group = self.w.state.group_of(tab.as_str());
        match group.map(|g| (g.pinned, g.name.as_str())) {
            Some((true, "Docs")) => "pinned in Docs",
            Some((true, _)) => "pinned in Lane",
            Some((false, _)) => "in a group",
            None if now.pin.is_some() => "a pinned row",
            None => "unpinned",
        }
    }

    fn places(&self) -> [&'static str; 2] {
        [self.place(&self.half[0]), self.place(&self.half[1])]
    }

    fn pinned_halves(&self) -> usize {
        let tabs = self.w.state.tabs.values();
        let half = tabs.filter(|t| t.url.starts_with(HALF));
        half.filter(|t| self.w.state.in_pinned_container(t.id.as_str()))
            .count()
    }

    fn keeps_every_page(&self, why: &str) {
        for page in &self.seen {
            let open = self.w.state.tabs.values().any(|t| t.url == *page);
            let mut closed = self.w.state.closed.tabs.iter();
            let listed = closed.any(|c| c.tab.url == *page);
            assert!(open || listed, "{why}: {page}");
        }
    }
}

const LANES: [(Lane, Lane); 3] = [
    (Lane::Row, Lane::Folder),
    (Lane::Folder, Lane::Folder),
    (Lane::Folder, Lane::Row),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    SetPin,
    PinTabs,
    OutOfTheFolder,
    MoveTabs,
}

const HOWS: [How; 4] = [
    How::SetPin,
    How::PinTabs,
    How::OutOfTheFolder,
    How::MoveTabs,
];

impl How {
    fn unpins_a_half_in(self, lane: Lane) -> bool {
        match self {
            How::SetPin => lane == Lane::Row,
            How::PinTabs => true,
            How::OutOfTheFolder => lane == Lane::Folder,
            How::MoveTabs => false,
        }
    }
}

#[test]
fn a_half_unpinned_in_one_window_is_not_pinned_again_by_the_other() {
    let mut wrong = Vec::new();
    for (lead_in, half_from) in LANES {
        for made_in in [0, 1] {
            for loaded in [true, false] {
                for how in HOWS {
                    let why = format!(
                        "{lead_in:?}, from {half_from:?}, made in {made_in}, loaded {loaded}, {how:?}"
                    );
                    let mut p = Shared::split(lead_in, half_from, made_in, loaded);
                    let before = p.places();
                    let (tab, tabs) = (p.half[1].clone(), vec![p.half[1].clone()]);
                    p.w.act(match how {
                        How::SetPin => Action::SetPin { tab, pin: None },
                        How::PinTabs => Action::PinTabs { tabs, pin: None },
                        How::OutOfTheFolder => Action::RemoveFromGroups { tabs },
                        How::MoveTabs => Action::MoveTabs {
                            tabs,
                            window: p.windows[1].clone(),
                            before: Some(p.ordinary.clone()),
                        },
                    });
                    check_invariants(&p.w.state);
                    p.keeps_every_page(&why);
                    if !how.unpins_a_half_in(lead_in) {
                        assert_eq!(p.places(), before, "{why}: it stays pinned");
                        assert_eq!(p.pinned_halves(), 2, "{why}");
                        continue;
                    }
                    assert_eq!(p.places()[1], "unpinned", "{why}");
                    if p.pinned_halves() != 0 {
                        wrong.push(why.clone());
                    }
                    let window = Some(p.windows[1].clone());
                    let _ = p.w.try_act(Action::ReopenClosed { window });
                    if p.pinned_halves() != 0 {
                        wrong.push(format!("{why}, then reopened"));
                    }
                    p.w.state = reloaded(&p.w.state, p.w.now + 1);
                    if p.pinned_halves() != 0 {
                        wrong.push(format!("{why}, then restarted"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "pinned again: {wrong:#?}");
}

#[test]
fn a_half_goes_back_to_its_folder_when_the_split_ends() {
    let mut wrong = Vec::new();
    for (lead_in, half_from) in LANES {
        for made_in in [0, 1] {
            for loaded in [true, false] {
                for way in ["exit", "remove"] {
                    let why = format!(
                        "{lead_in:?}, from {half_from:?}, made in {made_in}, loaded {loaded}, {way}"
                    );
                    let mut p = Shared::split(lead_in, half_from, made_in, loaded);
                    let tab = p.half[1].clone();
                    let split = p.w.state.split_of(tab.as_str()).expect("a split");
                    let split = split.id.clone();
                    p.w.act(match way {
                        "exit" => Action::Unsplit { split },
                        _ => Action::RemoveFromSplit { tab },
                    });
                    check_invariants(&p.w.state);
                    let home = match half_from {
                        Lane::Row => "a pinned row",
                        Lane::Folder => "pinned in Docs",
                    };
                    if p.places() != [home, home] {
                        wrong.push(format!("{why}: {:?}", p.places()));
                    }
                    p.keeps_every_page(&why);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "not back: {wrong:#?}");
}
