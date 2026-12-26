use crate::ids::{GroupId, TabId, WindowId};
use crate::state::BrowserState;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderOpening {
    pub tab: TabId,
    pub folder: GroupId,
    pub moved: bool,
}

impl BrowserState {
    pub(crate) fn still_where_it_opened(&self, tab: &str) -> bool {
        let folder = self.group_of(tab).map(|g| &g.id);
        let opening = self
            .tabs
            .get(tab)
            .and_then(|t| self.windows.get(&t.window_id))
            .and_then(|w| w.chrome.folder_opening.as_ref())
            .filter(|opening| opening.tab.as_str() == tab);
        match opening {
            Some(opening) => {
                !opening.moved && folder == Some(&opening.folder) && !self.in_pinned_container(tab)
            }
            None => folder.is_none(),
        }
    }
}

pub(crate) fn settle_folder_openings(next: &mut BrowserState, prev: &BrowserState) -> bool {
    if Arc::ptr_eq(&next.groups, &prev.groups) {
        return false;
    }
    let moved: Vec<WindowId> = next
        .windows
        .values()
        .filter(|w| {
            w.chrome.folder_opening.as_ref().is_some_and(|opening| {
                !opening.moved && !next.still_where_it_opened(opening.tab.as_str())
            })
        })
        .map(|w| w.id.clone())
        .collect();
    for id in &moved {
        if let Some(w) = Arc::make_mut(&mut next.windows).get_mut(id)
            && let Some(opening) = &mut Arc::make_mut(w).chrome.folder_opening
        {
            opening.moved = true;
        }
    }
    !moved.is_empty()
}
