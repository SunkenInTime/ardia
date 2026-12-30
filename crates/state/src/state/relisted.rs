use super::*;

impl SessionData {
    fn loads_profile(&self, profile: &ProfileId) -> bool {
        self.profiles.contains_key(profile)
            || (self.profiles.is_empty() && profile.as_str() == crate::ids::DEFAULT_PROFILE_ID)
    }

    pub(crate) fn holds_pages(&self) -> bool {
        let listed = listed_tabs(self);
        let survives = |at: usize, tab: &Tab| {
            self.loads_profile(&tab.profile_id) && (listed[at] || can_relist(tab))
        };
        if self.tabs.values().enumerate().any(|(at, tab)| {
            survives(at, tab) && (tab.is_pinned() || !crate::tabs::is_new_tab_url(&tab.url))
        }) || self
            .parked_pins
            .iter()
            .any(|(profile, pins)| self.loads_profile(profile) && !pins.tabs.is_empty())
        {
            return true;
        }
        if !self.groups.values().any(|group| group.pinned) {
            return false;
        }
        let saved = self
            .groups
            .iter()
            .map(|(id, group)| (id.clone(), Arc::new(group.clone())))
            .collect();
        let (groups, _) = restored_groups(saved, |id| {
            let (at, _, tab) = self.tabs.get_full(id)?;
            survives(at, tab).then_some(tab)
        });
        groups.values().any(|group| group.pinned)
    }
}

pub(super) fn restored_groups<'a>(
    mut groups: Groups,
    tab: impl Fn(&TabId) -> Option<&'a Tab>,
) -> (Groups, usize) {
    let mut discarded = 0;
    groups.retain(|_, group| {
        let group = Arc::make_mut(group);
        let before = group.tab_ids.len();
        group.tab_ids.retain(|id| {
            tab(id).is_some_and(|tab| {
                tab.window_id == group.window_id
                    && tab.profile_id == group.profile_id
                    && tab.pin.is_none()
            })
        });
        discarded += before - group.tab_ids.len();
        discarded += usize::from(group.tab_ids.is_empty());
        !group.tab_ids.is_empty()
    });
    let snapshot = groups.clone();
    groups::reparent(&mut groups, &snapshot);
    let nested = groups::nest_groups(&groups);
    for (id, before) in &groups {
        match nested.get(id) {
            Some(after) if Arc::ptr_eq(before, after) => {}
            Some(after) => {
                let kept: HashSet<_> = after.tab_ids.iter().collect();
                discarded += before.tab_ids.iter().filter(|t| !kept.contains(*t)).count()
            }
            None => discarded += before.tab_ids.len() + 1,
        }
    }
    (nested, discarded)
}

fn can_relist(tab: &Tab) -> bool {
    tab.is_pinned() || !crate::tabs::is_blank_address(&tab.url)
}

fn listed_tabs(data: &SessionData) -> Vec<bool> {
    let mut listed = vec![false; data.tabs.len()];
    for window in data.windows.values() {
        for id in &window.tab_ids {
            if let Some((at, _, tab)) = data.tabs.get_full(id)
                && tab.window_id == window.id
            {
                listed[at] = true;
            }
        }
    }
    listed
}

pub(super) fn relist(data: &mut SessionData, now: Millis) -> usize {
    let listed = listed_tabs(data);
    if listed.iter().all(|listed| *listed) {
        return 0;
    }
    let unlisted: Vec<(TabId, WindowId, ProfileId)> = data
        .tabs
        .values()
        .zip(listed)
        .filter_map(|(tab, listed)| (!listed).then_some(tab))
        .filter(|tab| can_relist(tab))
        .filter(|tab| data.loads_profile(&tab.profile_id))
        .map(|tab| {
            (
                tab.id.clone(),
                tab.window_id.clone(),
                tab.profile_id.clone(),
            )
        })
        .collect();
    let found = unlisted.len();
    for (tab, window, profile) in unlisted {
        data.windows
            .entry(window.clone())
            .or_insert_with(|| BrowserWindow::new(window, WindowKind::Main, profile, now))
            .tab_ids
            .push(tab);
    }
    found
}
