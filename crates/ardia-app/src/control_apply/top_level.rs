use std::collections::HashSet;

use ardia_state::actions::Action;
use ardia_state::groups;
use ardia_state::model::TabPin;
use ardia_state::{GroupId, TabId};

use super::{Placement, Runner, Space};

impl Runner<'_> {
    pub(super) fn lift_tabs(&self, tabs: &[TabId], parent: Option<&GroupId>) {
        for _ in 0..=groups::MAX_GROUP_DEPTH {
            let state = self.s();
            let leaving: Vec<_> = tabs
                .iter()
                .filter(|id| {
                    state
                        .group_of(id.as_str())
                        .is_some_and(|g| Some(&g.id) != parent)
                })
                .cloned()
                .collect();
            if leaving.is_empty()
                || self
                    .act(Action::RemoveFromGroups { tabs: leaving })
                    .is_none()
            {
                break;
            }
        }
    }

    pub(super) fn top_placement(&self, ids: &[TabId], to: &Space) -> Placement {
        let state = self.s();
        let section = |id: &TabId| {
            let tab = state.tab(id.as_str())?;
            state
                .in_pinned_container(id.as_str())
                .then(|| tab.pin.as_ref().is_none_or(TabPin::is_row))
        };
        let row = section(&ids[0]);
        Placement {
            pinned: row.is_some(),
            row,
            group: row.is_none().then_some(None),
            before: self
                .besides_own_group(ids, to)
                .filter(|id| section(id) == row),
        }
    }

    pub(super) fn place_moved(&self, ids: &[TabId], to: &Space, placement: &Placement) {
        if placement.pinned || placement.group == Some(None) {
            self.move_top_level(ids, to, placement);
            return;
        }
        self.place_each(ids, placement);
        if ids.len() < 2 || placement.before.is_some() {
            return;
        }
        let state = self.s();
        let Some(window) = state.window(to.window.as_str()) else {
            return;
        };
        let moving: HashSet<_> = ids.iter().collect();
        let Some(first) = window.tab_ids.iter().position(|id| moving.contains(id)) else {
            return;
        };
        let tail = &window.tab_ids[first..];
        if !tail.starts_with(ids) {
            self.act(Action::MoveTabs {
                tabs: ids.to_vec(),
                window: to.window.clone(),
                before: tail.iter().find(|id| !moving.contains(*id)).cloned(),
            });
        }
    }

    fn move_top_level(&self, ids: &[TabId], to: &Space, placement: &Placement) {
        let state = self.s();
        let row = placement.row;
        if ids.iter().any(|id| {
            state.group_of(id.as_str()).is_some()
                || state
                    .tab(id.as_str())
                    .and_then(|t| t.pin.as_ref())
                    .map(TabPin::is_row)
                    != row
        }) {
            self.act(Action::PinTabs {
                tabs: ids.to_vec(),
                pin: row.map(|row| if row { TabPin::Row } else { TabPin::TILE }),
            });
        }
        self.act(Action::MoveTabs {
            tabs: ids.to_vec(),
            window: to.window.clone(),
            before: placement.before.clone(),
        });
    }
}
