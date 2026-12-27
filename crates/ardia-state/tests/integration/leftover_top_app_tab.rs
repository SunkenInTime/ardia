use std::sync::Arc;

use crate::common::{World, check_invariants, reloaded};
use ardia_state::actions::{Action, PageUpdate, ProfilePatch};
use ardia_state::model::TabPin;
use ardia_state::tabs::Tab;
use ardia_state::{ProfileId, TabId, WindowId};

const MAIL: &str = "https://mail.example/";
const LETTER: &str = "https://mail.example/read/7";
const GARDEN: &str = "https://garden.example/";
const WORK_IN: [&[usize]; 4] = [&[0], &[0, 9], &[1], &[0, 1]];

struct Leftover {
    w: World,
    window: WindowId,
    personal: ProfileId,
    work: ProfileId,
    tab: TabId,
}

impl Leftover {
    fn new(page: &str, work_in: &[usize]) -> Leftover {
        let mut w = World::new();
        let personal = w.default_profile();
        let work = w.create_profile("Work");
        w.act(Action::ShareProfileData {
            profile: work.clone(),
            with: personal.clone(),
        });
        for profile in [personal.clone(), work.clone()] {
            let patch = ProfilePatch {
                share_top_apps: Some(true),
                ..ProfilePatch::default()
            };
            w.act(Action::UpdateProfile { profile, patch });
        }
        let window = w.open();
        for home in [MAIL, GARDEN] {
            let tab = w.tab_in(&window, &personal, home);
            w.set_pin(&tab, Some(TabPin::TILE));
        }
        let mut windows = vec![window.clone()];
        if work_in.iter().any(|n| *n > 0) {
            windows.push(w.open());
        }
        for n in work_in.iter().filter(|n| **n < 2) {
            w.tab_in(&windows[*n], &work, "https://notes.example/");
        }
        let mut all = Leftover {
            w,
            window,
            personal,
            work,
            tab: TabId::new("none yet"),
        };
        let mail = all.top_app(&all.personal, MAIL).expect("Mail").id.clone();
        all.w.act(Action::ActivateTab { tab: mail });
        let tab = all.w.active(&all.window);
        let update = PageUpdate {
            url: Some(page.into()),
            ..PageUpdate::default()
        };
        all.w.act(Action::UpdatePage { tab, update });
        let works = all
            .top_app(&all.work, MAIL)
            .expect("Work's Mail")
            .id
            .clone();
        for pin in [TabPin::Row, TabPin::TILE] {
            let tab = works.clone();
            all.w.act(Action::SetPin {
                tab,
                pin: Some(pin),
            });
        }
        let s = &all.w.state;
        let mut left = s.windows[&all.window].tab_ids.iter().map(|id| &s.tabs[id]);
        let left = left.find(|t| t.profile_id == all.personal && t.pin.is_none() && t.url == page);
        all.tab = left.expect("an open Mail is left").id.clone();
        all
    }

    fn top_app(&self, profile: &ProfileId, home: &str) -> Option<&Arc<Tab>> {
        let alone = |t: &&Arc<Tab>| {
            t.pin
                .as_ref()
                .is_some_and(|p| p.is_tile() && p.folder().is_none())
        };
        let mut tabs = self.w.state.tabs.values().filter(alone);
        tabs.find(|t| t.profile_id == *profile && t.pin_home() == home)
    }

    fn saved_by_an_older_version(&mut self) {
        let key = self
            .top_app(&self.personal, MAIL)
            .expect("Mail")
            .pin_key()
            .to_owned();
        let tab = Arc::make_mut(&mut self.w.state.tabs)
            .get_mut(&self.tab)
            .unwrap();
        Arc::make_mut(tab).pin_key = Some(key.clone());
        self.w.state = reloaded(&self.w.state, self.w.now + 1);
        let tab = &self.w.state.tabs[&self.tab];
        let top_app = self.top_app(&self.personal, MAIL).expect("Mail");
        assert_ne!(tab.pin_key(), top_app.pin_key(), "each has its own key");
        assert_eq!(top_app.pin_key(), key, "the Top App keeps it");
        check_invariants(&self.w.state);
    }

    fn dropped_on_garden(&mut self, page: &str) -> Vec<String> {
        let onto = self
            .top_app(&self.personal, GARDEN)
            .expect("Garden")
            .id
            .clone();
        let (tabs, before) = (vec![self.tab.clone()], None);
        self.w.act(Action::AddToTileFolder { tabs, onto, before });
        check_invariants(&self.w.state);
        let mut wrong = Vec::new();
        for (name, profile) in [("Personal", &self.personal), ("Work", &self.work)] {
            if self.top_app(profile, MAIL).is_none() {
                wrong.push(format!("{name}: the Top App Mail is gone"));
            }
            let tabs = self
                .w
                .state
                .tabs
                .values()
                .filter(|t| t.profile_id == *profile);
            let tabs =
                tabs.filter(|t| t.window_id == self.window || self.work_only_elsewhere(profile));
            let inside = tabs.filter(|t| t.pin.as_ref().is_some_and(|p| p.folder().is_some()));
            let mut homes: Vec<&str> = inside.map(|t| t.pin_home()).collect();
            homes.sort_unstable();
            homes.dedup();
            let mut want = [GARDEN, page];
            want.sort_unstable();
            if homes != want {
                wrong.push(format!("{name}: the folder holds {homes:?}"));
            }
        }
        wrong
    }

    fn work_only_elsewhere(&self, profile: &ProfileId) -> bool {
        let here = &self.w.state.windows[&self.window].tab_ids;
        let mut here = here.iter().map(|id| &self.w.state.tabs[id]);
        here.all(|t| t.profile_id != *profile)
    }
}

fn all_ways(from_an_older_version: bool) {
    let mut wrong = Vec::new();
    for page in [LETTER, MAIL] {
        for work_in in WORK_IN {
            let mut all = Leftover::new(page, work_in);
            if from_an_older_version {
                all.saved_by_an_older_version();
            }
            let found = all.dropped_on_garden(page);
            if !found.is_empty() {
                wrong.push(format!("Mail on {page}, Work in {work_in:?}: {found:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn an_open_tab_left_by_a_top_app_makes_a_folder_without_taking_its_place() {
    all_ways(false);
}

#[test]
fn an_open_tab_saved_with_the_key_of_a_top_app_does_not_take_its_place() {
    all_ways(true);
}
