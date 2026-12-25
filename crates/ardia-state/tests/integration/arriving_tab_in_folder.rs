use crate::common::{World, check_invariants};
use ardia_state::actions::{Action, GroupPatch, NewTab};
use ardia_state::model::{Orientation, TabPin};
use ardia_state::settings::NewTabPosition;
use ardia_state::windows::WindowKind;
use ardia_state::{GroupId, TabId, WindowId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Loose,
    Folder,
    FoldedFolder,
    NestedFolder,
    SplitInFolder,
    PinnedRow,
    PinnedFolder,
}

const PLACES: [Place; 7] = [
    Place::Loose,
    Place::Folder,
    Place::FoldedFolder,
    Place::NestedFolder,
    Place::SplitInFolder,
    Place::PinnedRow,
    Place::PinnedFolder,
];

const POSITIONS: [NewTabPosition; 3] = [
    NewTabPosition::Top,
    NewTabPosition::Bottom,
    NewTabPosition::NextToCurrent,
];

impl Place {
    fn in_an_ordinary_folder(self) -> bool {
        matches!(
            self,
            Place::Folder | Place::FoldedFolder | Place::NestedFolder | Place::SplitInFolder
        )
    }
}

struct Scene {
    w: World,
    win: WindowId,
    current: TabId,
    after: TabId,
    folders: Vec<GroupId>,
}

impl Scene {
    fn new(place: Place, position: NewTabPosition) -> Scene {
        let mut w = World::new();
        let win = w.open();
        let [_, a, b, c, _] =
            ["first", "a", "b", "c", "last"].map(|name| w.open_tab(&win, &format!("{name}.com")));
        let folder = |w: &mut World, tabs: &[&TabId], pinned: bool| {
            w.act(Action::GroupTabs {
                tabs: tabs.iter().map(|t| (*t).clone()).collect(),
                name: "Folder".into(),
                pinned,
            })
            .group
            .expect("a folder")
        };
        let mut after = a.clone();
        let folders = match place {
            Place::Loose => Vec::new(),
            Place::Folder | Place::FoldedFolder => vec![folder(&mut w, &[&a, &b, &c], false)],
            Place::NestedFolder => {
                let outer = folder(&mut w, &[&a, &b, &c], false);
                vec![folder(&mut w, &[&a, &b], false), outer]
            }
            Place::SplitInFolder => {
                let made = folder(&mut w, &[&a, &b, &c], false);
                w.act(Action::SplitTabs {
                    tabs: vec![a.clone(), b.clone()],
                    orientation: Orientation::Horizontal,
                });
                after = b;
                vec![made]
            }
            Place::PinnedRow => {
                w.set_pin(&a, Some(TabPin::Row));
                Vec::new()
            }
            Place::PinnedFolder => vec![folder(&mut w, &[&a, &b, &c], true)],
        };
        w.act(Action::ActivateTab { tab: a.clone() });
        if place == Place::FoldedFolder {
            w.act(Action::UpdateGroup {
                group: folders[0].clone(),
                patch: GroupPatch {
                    collapsed: Some(true),
                    ..GroupPatch::default()
                },
            });
        }
        w.set_setting("newTabPosition", position);
        Scene {
            w,
            win,
            current: a,
            after,
            folders,
        }
    }

    fn open_from_little_ardia(&mut self) -> TabId {
        let little = self
            .w
            .act(Action::OpenWindow {
                kind: WindowKind::LittleArdia,
                profile: None,
                url: Some("https://little.example/".into()),
                frame: None,
            })
            .window
            .expect("a Little Ardia window");
        let page = self.w.active(&little);
        self.w.act(Action::PromoteLittleArdia { window: little });
        check_invariants(&self.w.state);
        page
    }

    fn open_from_peek(&mut self, behind: bool) -> TabId {
        let page = self
            .w
            .act(Action::OpenPeek {
                window: self.win.clone(),
                url: "https://peek.example/".into(),
                source: Some(self.current.clone()),
            })
            .tab
            .expect("a peek");
        let window = self.win.clone();
        self.w.act(if behind {
            Action::PromotePeekBehind { window }
        } else {
            Action::PromotePeek { window }
        });
        check_invariants(&self.w.state);
        page
    }

    fn index_of(&self, tab: &TabId) -> usize {
        self.w
            .order(&self.win)
            .iter()
            .position(|t| t == tab)
            .expect("a listed tab")
    }

    fn assert_beside(&self, page: &TabId, case: &str) {
        assert_eq!(
            self.index_of(page),
            self.index_of(&self.after) + 1,
            "{case}"
        );
        assert_eq!(
            self.w.state.group_of(page.as_str()).map(|g| &g.id),
            self.folders.first(),
            "{case}"
        );
        for folder in &self.folders {
            assert!(self.w.state.groups[folder].tab_ids.contains(page), "{case}");
        }
    }
}

#[test]
fn a_little_ardia_page_lands_where_a_new_tab_does() {
    for place in PLACES {
        for position in POSITIONS {
            let case = format!("{place:?} {position:?}");
            let mut s = Scene::new(place, position);
            let mut twin = Scene::new(place, position);
            let page = s.open_from_little_ardia();
            let new = twin
                .w
                .act(Action::NewTab {
                    window: twin.win.clone(),
                    tab: NewTab::by_command(),
                })
                .tab
                .expect("a tab");
            assert_eq!(s.w.active(&s.win), page, "{case}");
            assert_eq!(s.index_of(&page), twin.index_of(&new), "{case}");
            if place.in_an_ordinary_folder() && position == NewTabPosition::NextToCurrent {
                s.assert_beside(&page, &case);
            } else {
                assert!(s.w.state.group_of(page.as_str()).is_none(), "{case}");
            }
        }
    }
}

#[test]
fn a_peek_opened_as_a_tab_joins_its_source_folder_whatever_new_tabs_do() {
    for place in PLACES {
        for position in POSITIONS {
            for behind in [false, true] {
                let case = format!("{place:?} {position:?} behind {behind}");
                let mut s = Scene::new(place, position);
                let page = s.open_from_peek(behind);
                let front = if behind { &s.current } else { &page };
                assert_eq!(&s.w.active(&s.win), front, "{case}");
                if place.in_an_ordinary_folder() {
                    s.assert_beside(&page, &case);
                } else {
                    assert!(s.w.state.group_of(page.as_str()).is_none(), "{case}");
                }
            }
        }
    }
}
