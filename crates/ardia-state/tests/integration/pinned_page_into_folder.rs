use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::model::TabPin;
use ardia_state::{BrowserState, TabId, WindowId};

const PAGE: &str = "https://page.example/";
const MATE: &str = "https://mate.example/";
const LOOSE: &str = "https://loose.example/";
const INSIDE: &str = "https://inside.example/";

#[derive(Clone, Copy, Debug)]
enum Pinned {
    AloneInAFolder,
    WithAnotherInAFolder,
    Row,
}

#[derive(Clone, Copy, Debug)]
enum Into {
    New,
    Open,
    Drop,
}

type Rows = Vec<(String, Option<(String, bool)>)>;

struct Scene {
    w: World,
    windows: Vec<WindowId>,
}

fn listed(s: &BrowserState, window: &WindowId, url: &str) -> TabId {
    let mut tabs = s.windows[window].tab_ids.iter();
    let found = tabs.find(|t| s.tabs[*t].url == url);
    found.expect("the page is listed").clone()
}

impl Scene {
    fn new(windows: usize, pinned: Pinned, loaded: usize, front: usize) -> Scene {
        let mut w = World::new();
        let windows: Vec<WindowId> = (0..windows).map(|_| w.open()).collect();
        w.set_setting("shareTabsAcrossWindows", true);
        let home = windows[0].clone();
        let mut tabs = vec![w.open_tab(&home, PAGE)];
        if matches!(pinned, Pinned::WithAnotherInAFolder) {
            tabs.push(w.open_tab(&home, MATE));
        }
        if matches!(pinned, Pinned::Row) {
            w.set_pin(&tabs[0], Some(TabPin::Row));
        } else {
            w.act(Action::GroupTabs {
                tabs,
                name: "Pinned".into(),
                pinned: true,
            });
        }
        let inside = w.open_tab(&home, INSIDE);
        w.act(Action::GroupTabs {
            tabs: vec![inside],
            name: "Open".into(),
            pinned: false,
        });
        w.open_tab(&home, LOOSE);
        let mut scene = Scene { w, windows };
        let loaded = scene.windows[loaded].clone();
        scene.focus(&loaded);
        let page = listed(&scene.w.state, &loaded, PAGE);
        scene.w.act(Action::ActivateTab { tab: page });
        let page = listed(&scene.w.state, &loaded, PAGE);
        scene.w.act(Action::UpdatePage {
            tab: page,
            update: PageUpdate {
                url: Some(PAGE.into()),
                loading: Some(false),
                ..PageUpdate::default()
            },
        });
        let loose = listed(&scene.w.state, &loaded, LOOSE);
        scene.w.act(Action::ActivateTab { tab: loose });
        let page = listed(&scene.w.state, &loaded, PAGE);
        assert!(scene.w.state.tabs[&page].page.has_page());
        let front = scene.windows[front].clone();
        scene.focus(&front);
        scene
    }

    fn focus(&mut self, window: &WindowId) {
        self.w.act(Action::FocusWindow {
            window: window.clone(),
        });
    }

    fn put_page(&mut self, into: Into, window: usize) {
        let window = &self.windows[window];
        let s = &self.w.state;
        let page = listed(s, window, PAGE);
        let inside = listed(s, window, INSIDE);
        let group = s.group_of(inside.as_str()).expect("a folder").id.clone();
        let tabs = vec![page.clone()];
        let action = match into {
            Into::New => Action::GroupTabs {
                tabs: vec![page, listed(s, window, LOOSE)],
                name: "New".into(),
                pinned: false,
            },
            Into::Open => Action::AddToGroup { group, tabs },
            Into::Drop => Action::DropIntoGroup { group, tabs },
        };
        self.w.act(action);
    }

    fn rows(&self, window: &WindowId) -> Rows {
        let s = &self.w.state;
        let tabs = s.windows[window].tab_ids.iter();
        let tabs = tabs.filter(|t| !s.tabs[*t].url.is_empty());
        let mut rows: Rows = tabs
            .map(|t| {
                let folder = s.group_of(t.as_str());
                let folder = folder.map(|g| (g.name.clone(), g.pinned));
                (s.tabs[t].url.clone(), folder)
            })
            .collect();
        rows.sort();
        rows
    }
}

#[test]
fn a_pinned_page_put_into_a_folder_stays_there_in_every_window() {
    let mut wrong = Vec::new();
    for windows in [2, 3] {
        for pinned in [
            Pinned::AloneInAFolder,
            Pinned::WithAnotherInAFolder,
            Pinned::Row,
        ] {
            for into in [Into::New, Into::Open, Into::Drop] {
                if matches!((pinned, into), (Pinned::Row, Into::Open)) {
                    continue;
                }
                let mut plain = Scene::new(windows, pinned, 0, 0);
                plain.put_page(into, 0);
                let expected = plain.rows(&plain.windows[0]);
                let folder = match into {
                    Into::New => "New",
                    Into::Open | Into::Drop => "Open",
                };
                let is_there = |(url, home): &(String, Option<(String, bool)>)| {
                    url == PAGE && home.as_ref().is_some_and(|(name, _)| name == folder)
                };
                assert!(expected.iter().any(is_there), "{pinned:?} to {into:?}");
                for (loaded, front) in (0..windows).flat_map(|l| (0..windows).map(move |f| (l, f)))
                {
                    let mut scene = Scene::new(windows, pinned, loaded, front);
                    scene.put_page(into, 0);
                    check_invariants(&scene.w.state);
                    for window in &scene.windows {
                        let rows = scene.rows(window);
                        if rows != expected {
                            wrong.push(format!(
                                "{windows} windows, {pinned:?} to {into:?}, page loaded in {loaded}, {front} in front, {window}: {rows:?} instead of {expected:?}"
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}
