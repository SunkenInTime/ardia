use super::*;

fn is_blank(s: &BrowserState, id: &TabId) -> bool {
    s.tabs.get(id).is_some_and(|t| {
        t.url.is_empty()
            && !t.page.has_page()
            && t.page.wake.is_none()
            && t.live_item.is_none()
            && s.split_of(id.as_str()).is_none()
    })
}

fn own_blank_tabs(s: &BrowserState, group: &TabGroup) -> Vec<TabId> {
    let mut own = group.tab_ids.clone();
    own.retain(|t| is_blank(s, t) && s.group_of(t.as_str()).is_some_and(|g| g.id == group.id));
    own
}

fn own_page_tabs(s: &BrowserState, group: &TabGroup) -> Vec<TabId> {
    let mut own = group.tab_ids.clone();
    own.retain(|t| {
        s.tabs.get(t).is_some_and(|t| !t.url.is_empty())
            && s.split_of(t.as_str()).is_none()
            && s.group_of(t.as_str()).is_some_and(|g| g.id == group.id)
    });
    own
}

impl Tx<'_> {
    pub(super) fn join_folders_to_their_pins(&mut self) {
        let place = |g: &TabGroup| {
            let key = g.pin_key().to_owned();
            (g.window_id.clone(), g.profile_id.clone(), key)
        };
        let groups = Arc::clone(&self.s.groups);
        let pins: HashMap<_, &GroupId> = groups
            .values()
            .filter(|g| g.pinned && is_regular(self.s.windows.get(&g.window_id)))
            .map(|g| (place(g), &g.id))
            .collect();
        if pins.is_empty() {
            return;
        }
        let mut outdated: Vec<(SplitId, TabId)> = Vec::new();
        for split in self.s.splits.values() {
            for (tab, origin) in &split.origins {
                let Some(t) = self.s.tabs.get(tab) else {
                    continue;
                };
                let is_pinned_now = origin.groups.iter().any(|from| {
                    let key = from.pin_key.as_deref().unwrap_or(from.id.as_str());
                    let at = (t.window_id.clone(), t.profile_id.clone(), key.to_owned());
                    !from.pinned && pins.get(&at).is_some_and(|pin| **pin != from.id)
                });
                if is_pinned_now {
                    outdated.push((split.id.clone(), tab.clone()));
                }
            }
        }
        let member = ListMember::of(self.s);
        let is_shared = |t: &TabId| self.s.tabs.get(t).is_some_and(|t| member.holds(t));
        let mut twins: Vec<(&GroupId, &GroupId)> = groups
            .values()
            .filter(|g| !g.pinned)
            .filter_map(|g| Some((&g.id, *pins.get(&place(g))?)))
            .collect();
        twins.sort_by_key(|(open, _)| std::cmp::Reverse(groups::depth(&groups, open.as_str())));
        let holds_shared = |g: &GroupId| groups[g].tab_ids.iter().any(is_shared);
        let before = twins
            .iter()
            .any(|(open, _)| holds_shared(open))
            .then(|| self.s.clone());
        for (split, tab) in &outdated {
            self.set_pane_origin(split, Some(tab), None);
        }
        let joined = twins.into_iter();
        let to_show: Vec<TabId> = joined
            .filter_map(|(open, pin)| self.join_folder_to_pin(open, pin))
            .collect();
        if let Some(before) = before {
            self.mirror_tabs(&before);
        }
        for page in to_show {
            self.activate(&page);
        }
    }

    fn take_pin_settings(&mut self, tab: &TabId, pin: &TabId) {
        let Some(from) = self.s.tabs.get(pin).cloned() else {
            return;
        };
        let _ = self.edit_tab(tab, Topics::TABS, false, |t| {
            t.container_id = from.container_id.clone();
            t.custom_title = from.custom_title.clone();
            t.custom_icon = from.custom_icon.clone();
            t.tile_letters = from.tile_letters.clone();
            t.reopen_at_pinned_url = from.reopen_at_pinned_url;
        });
    }

    fn join_folder_to_pin(&mut self, open: &GroupId, pin: &GroupId) -> Option<TabId> {
        let (Some(folder), Some(pinned)) = (self.s.groups.get(open), self.s.groups.get(pin)) else {
            return None;
        };
        let window = folder.window_id.clone();
        let shown: HashSet<TabId> = self.s.windows[&window]
            .active_tab_ids
            .values()
            .cloned()
            .collect();
        let mut places = own_blank_tabs(self.s, pinned).into_iter();
        let mut blanks = own_blank_tabs(self.s, folder);
        blanks.sort_by_key(|t| !shown.contains(t));
        let mut homes = own_page_tabs(self.s, pinned);
        homes.retain(|t| !self.s.tabs[t].page.has_page());
        let pages = own_page_tabs(self.s, folder);
        let mut gone: Vec<TabId> = Vec::new();
        let mut to_show = None;
        for page in pages {
            let is_home = |home: &TabId| self.is_page_of_pin(&page, home);
            if let Some(at) = homes.iter().position(is_home) {
                let home = homes.remove(at);
                self.take_pin_settings(&page, &home);
                self.swap_places(&home, &page);
                for (_, reopened) in &mut self.out.reopened_tabs {
                    if *reopened == home {
                        *reopened = page.clone();
                    }
                }
                if shown.contains(&home) {
                    to_show = Some(page);
                }
                gone.push(home);
            }
        }
        for blank in blanks {
            if let Some(place) = places.next() {
                self.take_pin_settings(&blank, &place);
                self.swap_places(&place, &blank);
                gone.push(place);
            } else if !shown.contains(&blank) {
                gone.push(blank);
            }
        }
        let before = Arc::clone(&self.s.groups);
        let mut groups = (*before).clone();
        groups.shift_remove(open);
        groups::reparent(&mut groups, &before);
        self.set_groups(groups);
        self.rename_saved_folders(&HashMap::from([(open.clone(), pin.clone())]));
        self.remove_tabs(&gone, false);
        self.reorder_window(&window);
        to_show
    }
}
