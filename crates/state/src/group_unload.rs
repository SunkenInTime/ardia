use std::collections::HashSet;

use crate::GroupPatch;
use crate::groups::TabGroup;
use crate::state::BrowserState;
use crate::{Action, GroupId, TabId};

fn on_screen(state: &BrowserState, group: &TabGroup) -> HashSet<TabId> {
    let Some(active) = state
        .window(group.window_id.as_str())
        .and_then(|w| w.active_tab_ids.get(&group.profile_id))
    else {
        return HashSet::new();
    };
    let mut shown: HashSet<TabId> = state
        .split_of(active.as_str())
        .map(|s| s.tab_ids().into_iter().collect())
        .unwrap_or_default();
    shown.insert(active.clone());
    shown
}

fn has_page(state: &BrowserState, tab: &TabId) -> bool {
    state.tab(tab.as_str()).is_some_and(|t| t.page.has_page())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Minus {
    ShownWhenFolded,
    HiddenWhenFolded,
}

pub fn unload_group(state: &BrowserState, group: &GroupId, minus: Minus) -> Vec<Action> {
    let Some(g) = state.group(group.as_str()) else {
        return Vec::new();
    };
    let shown = on_screen(state, g);
    let (front, behind): (Vec<TabId>, Vec<TabId>) = g
        .tab_ids
        .iter()
        .filter(|t| has_page(state, t))
        .cloned()
        .partition(|t| shown.contains(t));
    let last_press = g.collapsed || minus == Minus::HiddenWhenFolded;
    let mut actions = Vec::new();
    if !front.is_empty() && behind.is_empty() && last_press {
        actions.push(Action::CloseTabs {
            tabs: front,
            last_closes_window: false,
        });
    } else if !behind.is_empty() {
        actions.push(Action::SleepTabs { tabs: behind });
    }
    if !g.collapsed {
        actions.push(Action::UpdateGroup {
            group: group.clone(),
            patch: GroupPatch {
                collapsed: Some(true),
                ..GroupPatch::default()
            },
        });
    }
    actions
}
