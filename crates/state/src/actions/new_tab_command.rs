use super::*;
use crate::folder_opening::FolderOpening;
use crate::settings::NewTabPosition;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NewTabSource {
    #[default]
    Elsewhere,
    NewTabCommand,
}

impl NewTab {
    pub fn by_command() -> Self {
        NewTab {
            source: NewTabSource::NewTabCommand,
            ..NewTab::default()
        }
    }
}

impl Tx<'_> {
    pub(super) fn move_in_as_new_tab(
        &mut self,
        id: &TabId,
        window: &WindowId,
    ) -> Result<(), ActionError> {
        let target = self.require_window(window)?;
        let tab = self.require_tab(id)?;
        let current = target.active_tab_ids.get(&tab.profile_id).cloned();
        let index = self.insertion_index(&target, &tab, false);
        self.move_tab(id, window, index)?;
        if self.join_current_group(id, current.as_ref()) {
            self.reorder_window(window);
        }
        Ok(())
    }

    pub(super) fn join_current_group(&mut self, id: &TabId, current: Option<&TabId>) -> bool {
        let (Some(tab), Some(current)) = (self.s.tabs.get(id), current) else {
            return false;
        };
        if tab.pin.is_some()
            || crate::strip_mode::new_tab_position_in(self.s, tab.window_id.as_str())
                != NewTabPosition::NextToCurrent
        {
            return false;
        }
        let Some(group) = self
            .s
            .group_of(current.as_str())
            .filter(|g| g.window_id == tab.window_id && g.profile_id == tab.profile_id)
        else {
            return false;
        };
        let window = tab.window_id.clone();
        let blank = tab.url.is_empty();
        let opening = FolderOpening {
            folder: group.id.clone(),
            pinned: group.pinned,
            moved: false,
        };
        self.join_group(&opening.folder, id);
        let at = self.after_panes_in_section(&self.s.windows[&window], current);
        if let Some(w) = self.window_mut_as(&window, Topics::WINDOWS | Topics::CHROME) {
            if let Some(from) = w.tab_ids.iter().position(|t| t == id)
                && from != at
            {
                w.tab_ids.remove(from);
                w.tab_ids.insert(at - usize::from(from < at), id.clone());
            }
            if blank {
                w.chrome.folder_openings.insert(id.clone(), opening);
            }
        }
        true
    }
}
