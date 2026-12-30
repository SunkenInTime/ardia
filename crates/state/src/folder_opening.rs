use crate::ids::{GroupId, TabId};
use crate::state::BrowserState;
use crate::tabs::Tab;
use crate::windows::BrowserWindow;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderOpening {
    pub folder: GroupId,
    pub pinned: bool,
    pub moved: bool,
}

impl BrowserState {
    pub(crate) fn keeps_pin_on_close(&self, tab: &Tab) -> bool {
        self.in_pinned_container(tab.id.as_str())
            && !self.untouched_blank_tab(tab)
            && self.blank_folder_source(tab).is_none()
    }

    fn blank_folder_source(&self, copy: &Tab) -> Option<&Tab> {
        let key = copy.pin_key.as_deref()?;
        if !self.blank_page(copy) || !self.in_pinned_container(copy.id.as_str()) {
            return None;
        }
        let source = self.tabs.get(key)?;
        (source.window_id != copy.window_id
            && source.profile_id == copy.profile_id
            && source.pin_key() == key
            && self.in_pinned_container(key)
            && self.untouched_blank_tab(source))
        .then_some(source)
    }

    pub(crate) fn unopened_folder_copies(&self, window: &BrowserWindow) -> Vec<TabId> {
        if window.chrome.folder_openings.is_empty() || self.windows.len() < 2 {
            return Vec::new();
        }
        self.tabs
            .values()
            .filter(|t| t.window_id != window.id && t.is_unloaded() && t.page.wake.is_none())
            .filter(|t| {
                self.blank_folder_source(t)
                    .is_some_and(|s| s.window_id == window.id)
            })
            .map(|t| t.id.clone())
            .collect()
    }

    pub(crate) fn untouched_blank_tab(&self, found: &Tab) -> bool {
        self.blank_page(found) && self.still_where_it_opened(found.id.as_str())
    }

    fn blank_page(&self, found: &Tab) -> bool {
        found.url.is_empty()
            && found.pinned_url.is_none()
            && found.pin.is_none()
            && found.live.navigation.is_none()
            && !found.live.loading
            && !found.live.can_go_back
            && !found.live.can_go_forward
            && !found.live.peek
            && self.split_of(found.id.as_str()).is_none()
    }

    fn still_where_it_opened(&self, tab: &str) -> bool {
        let folder = self.group_of(tab);
        let opening = self
            .tabs
            .get(tab)
            .and_then(|t| self.windows.get(&t.window_id))
            .and_then(|w| w.chrome.folder_openings.get(tab));
        match opening {
            Some(opening) => {
                !opening.moved
                    && folder.is_some_and(|g| g.id == opening.folder && g.pinned == opening.pinned)
            }
            None => folder.is_none(),
        }
    }
}

pub(crate) fn settle_folder_openings(next: &mut BrowserState, prev: &BrowserState) -> bool {
    let groups_changed = !Arc::ptr_eq(&next.groups, &prev.groups);
    if !groups_changed && Arc::ptr_eq(&next.tabs, &prev.tabs) {
        return false;
    }
    let mut changes = Vec::new();
    for w in next.windows.values() {
        for (id, opening) in &w.chrome.folder_openings {
            let keep = next
                .tabs
                .get(id)
                .is_some_and(|t| t.window_id == w.id && t.url.is_empty());
            if !keep
                || (groups_changed && !opening.moved && !next.still_where_it_opened(id.as_str()))
            {
                changes.push((w.id.clone(), id.clone(), keep));
            }
        }
    }
    for (window, id, keep) in &changes {
        if let Some(w) = Arc::make_mut(&mut next.windows).get_mut(window) {
            let openings = &mut Arc::make_mut(w).chrome.folder_openings;
            if *keep {
                openings[id].moved = true;
            } else {
                openings.shift_remove(id);
            }
        }
    }
    !changes.is_empty()
}
