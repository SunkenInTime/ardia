use crate::common::{World, check_invariants, reloaded};
use state::actions::{Action, Reopened};
use state::auto_clean_up::window_sweep;
use state::ids::EntryId;
use state::model::TabPin;
use state::windows::WindowKind;
use state::{BrowserState, IdGen, Millis, PageUpdate, ProfileId, TabId, WindowId};

#[test]
fn every_order_of_three_closes_in_one_millisecond_undoes_last_first() {
    for order in [
        [2, 0, 1],
        [2, 1, 0],
        [1, 0, 2],
        [1, 2, 0],
        [0, 2, 1],
        [0, 1, 2],
    ] {
        let mut w = World::new();
        let first = w.open();
        let tab = w.open_tab(&first, "https://tab.test/");
        let one = w.open_tab(&first, "https://one.test/");
        let two = w.open_tab(&first, "https://two.test/");
        w.act(Action::CreateGroup {
            tabs: vec![one, two],
            name: "Trip".into(),
        });
        let group = w.state.groups.keys().next().unwrap().clone();
        w.open_tab(&first, "https://front.test/");
        let window = w.open();
        w.open_tab(&window, "https://window.test/");
        let closes = [
            Action::CloseTabs {
                tabs: vec![tab],
                last_closes_window: false,
            },
            Action::CloseGroup { group },
            Action::CloseWindow { window },
        ];
        for i in order {
            w.state.apply(closes[i].clone(), w.now, &w.ids).unwrap();
        }
        for mut state in [w.state.clone(), reloaded(&w.state, w.now + 1)] {
            for i in order.into_iter().rev() {
                let undo = Action::ReopenClosed {
                    window: Some(first.clone()),
                };
                let out = state.apply(undo, w.now + 2, &w.ids).unwrap();
                let kind = match out.reopened.unwrap() {
                    Reopened::Tab(_) => 0,
                    Reopened::Group(_) => 1,
                    Reopened::Window(_) => 2,
                };
                assert_eq!(kind, i, "closed in order {order:?}");
                check_invariants(&state);
            }
            assert!(state.closed.is_empty());
        }
    }
}

const HOME: &str = "https://pin.test/";
const AWAY: &str = "https://pin.test/away";
const IDLE: &str = "https://idle.test/";
const FRONT: &str = "https://front.test/";
const MANUAL: &str = "https://manual.test/";
const KEPT: &str = "https://kept.test/";
const SHOWN: &str = "https://shown.test/";
const AFTER: Millis = 60_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Sweep,
    Restore,
    CloseTab,
    CloseWindow,
    Reset,
    Delete,
    Undo,
    RestoreWindow,
}

struct Scenario {
    ids: IdGen,
    now: Millis,
    first: WindowId,
    second: WindowId,
    pin: TabId,
    tab: TabId,
    idle: TabId,
    profile: ProfileId,
}

#[derive(Clone)]
struct Walk {
    state: BrowserState,
    path: Vec<Step>,
    stack: Vec<Step>,
    archived: Option<EntryId>,
}

impl Walk {
    fn advance(&mut self, step: Step, case: &Scenario) -> bool {
        use Step::*;
        let s = &mut self.state;
        let window = case.second.clone();
        let action = match step {
            Sweep if !self.path.contains(&CloseWindow) && !self.path.contains(&Delete) => {
                assert!(window_sweep(s, &window, AFTER, case.now - 1).is_empty());
                let tabs = window_sweep(s, &window, AFTER, case.now);
                assert_eq!(tabs.as_slice(), std::slice::from_ref(&case.idle));
                Action::CleanUpTabs { tabs }
            }
            Restore if self.archived.is_some() => Action::RestoreClosed {
                id: self.archived.take().unwrap(),
                window: Some(case.first.clone()),
            },
            CloseTab => Action::CloseTabs {
                tabs: vec![case.tab.clone()],
                last_closes_window: false,
            },
            CloseWindow => Action::CloseWindow { window },
            Reset => Action::ReturnToPinnedUrl {
                tab: case.pin.clone(),
            },
            Delete => Action::DeleteProfile {
                profile: case.profile.clone(),
            },
            Undo if !self.stack.is_empty() => Action::ReopenClosed { window: None },
            RestoreWindow if self.stack.contains(&CloseWindow) => Action::RestoreClosed {
                id: s.closed.windows.last().unwrap().id.clone(),
                window: None,
            },
            _ => return false,
        };
        self.path.push(step);
        let before = s.clone();
        let result = s.apply(action, case.now, &case.ids);
        if matches!(step, Restore | RestoreWindow | Undo | Sweep) {
            for w in before.windows.values() {
                if let Some(id) = w.active_tab() {
                    assert_eq!(s.tabs[id].url, before.tabs[id].url, "{:?}", self.path);
                }
            }
        }
        if step == Restore && self.path.contains(&Delete) {
            assert!(result.is_err(), "{:?}", self.path);
            return true;
        }
        let out = result.unwrap_or_else(|e| panic!("{:?} {e}", self.path));
        match step {
            Sweep => self.archived = Some(s.closed.cleaned_tabs[0].id.clone()),
            CloseTab | CloseWindow => self.stack.push(step),
            Undo => match (self.stack.pop(), out.reopened) {
                (Some(CloseTab), Some(Reopened::Tab(id))) => assert_eq!(s.tabs[&id].url, MANUAL),
                (Some(CloseWindow), Some(Reopened::Window(_))) => {}
                other => panic!("{:?} {other:?}", self.path),
            },
            RestoreWindow => self.stack.retain(|entry| *entry != CloseWindow),
            _ => {}
        }
        true
    }

    fn check(&self, case: &Scenario) {
        use Step::*;
        let s = &self.state;
        let path = &self.path;
        let deleted = path.contains(&Delete);
        assert_eq!(s.profiles.contains_key(&case.profile), !deleted, "{path:?}");
        assert_eq!(
            s.tabs[&case.pin].url,
            if path.contains(&Reset) { HOME } else { AWAY },
            "{path:?}"
        );
        assert_eq!(
            s.closed.cleaned_tabs.len(),
            usize::from(!deleted && self.archived.is_some()),
            "{path:?}"
        );
        assert_eq!(
            s.closed.tabs.len() + s.closed.windows.len(),
            self.stack.len(),
            "{path:?}"
        );
        let expected = self.stack.last().map(|step| match step {
            CloseTab => &s.closed.tabs[0].id,
            CloseWindow => &s.closed.windows[0].id,
            _ => unreachable!(),
        });
        assert_eq!(
            s.newest_closed(None).as_ref().map(|entry| entry.id()),
            expected,
            "{path:?}"
        );
        assert!(
            s.windows
                .values()
                .all(|w| s.profiles.contains_key(&w.profile_id)),
            "{path:?}"
        );
        assert!(
            s.closed.windows.iter().all(|w| w
                .window
                .profile_id
                .as_ref()
                .is_some_and(|p| s.profiles.contains_key(p))),
            "{path:?}"
        );
        let mut pages = Vec::new();
        for tab in s.tabs.values() {
            assert!(s.profiles.contains_key(&tab.profile_id), "{path:?}");
            if !tab.is_pinned() && !tab.url.is_empty() {
                pages.push(tab.url.as_str());
            }
        }
        for tab in s.closed.snapshots() {
            assert!(s.profiles.contains_key(&tab.profile_id), "{path:?}");
            if !tab.url.is_empty() {
                pages.push(tab.url.as_str());
            }
        }
        let mut wanted = vec![FRONT, KEPT, MANUAL];
        if !deleted {
            wanted.extend([IDLE, SHOWN]);
        }
        pages.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(pages, wanted, "{path:?}");
        check_invariants(s);
    }

    fn explore(&self, case: &Scenario) -> usize {
        use Step::*;
        let mut count = 1;
        for step in [
            Sweep,
            Restore,
            CloseTab,
            CloseWindow,
            Reset,
            Delete,
            Undo,
            RestoreWindow,
        ] {
            if step != Undo && self.path.contains(&step) {
                continue;
            }
            let mut next = self.clone();
            if next.advance(step, case) {
                next.check(case);
                count += next.explore(case);
            }
        }
        count
    }
}

#[test]
fn every_interleaving_of_cleanup_reset_deletion_and_undo_keeps_live_pages() {
    let mut w = World::new();
    let first = w
        .act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: Some(HOME.into()),
            frame: None,
        })
        .window
        .unwrap();
    let pin = w.active(&first);
    w.set_pin(&pin, Some(TabPin::Row));
    w.act(Action::UpdatePage {
        tab: pin.clone(),
        update: PageUpdate {
            url: Some(AWAY.into()),
            ..PageUpdate::default()
        },
    });
    let tab = w.open_tab(&first, MANUAL);
    w.open_tab(&first, FRONT);
    let profile = w.create_profile("Temporary");
    let kept = w.create_profile("Kept");
    let second = w
        .act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(profile.clone()),
            url: Some(IDLE.into()),
            frame: None,
        })
        .window
        .unwrap();
    let idle = w.active(&second);
    w.tab_in(&second, &kept, KEPT);
    w.open_tab(&second, SHOWN);
    let case = Scenario {
        ids: w.ids,
        now: w.now + AFTER,
        first,
        second,
        pin,
        tab,
        idle,
        profile,
    };
    let start = Walk {
        state: w.state,
        path: Vec::new(),
        stack: Vec::new(),
        archived: None,
    };
    start.check(&case);
    assert_eq!(start.explore(&case), 8270);
}
