use super::*;

mod folder_copies;

type Lists = HashSet<(ProfileId, WindowId)>;

#[derive(Default)]
pub(super) struct Deduplicated {
    changed: Lists,
    received: Lists,
}

impl Deduplicated {
    pub(super) fn changed(&self, profile: &ProfileId, window: &WindowId) -> bool {
        self.changed.contains(&(profile.clone(), window.clone()))
    }

    pub(super) fn receivers_first(
        &self,
        prev: &BrowserState,
        profile: &ProfileId,
        sections: &[(WindowId, Section)],
        mut order: Vec<usize>,
    ) -> Vec<usize> {
        order.sort_by_cached_key(|i| {
            let (window, x) = &sections[*i];
            !self.received.contains(&(profile.clone(), window.clone()))
                && !takes_in(prev, profile, window, x)
                && !files_a_pinned_page(prev, x)
        });
        order
    }
}

fn moved_in(prev: &BrowserState, window: &WindowId, id: &TabId) -> bool {
    prev.tabs
        .get(id)
        .is_some_and(|was| was.window_id != *window)
}

pub(super) fn takes_in(
    prev: &BrowserState,
    profile: &ProfileId,
    window: &WindowId,
    x: &Section,
) -> bool {
    let arrivals: Vec<&Item> = x
        .items
        .iter()
        .filter(|i| moved_in(prev, window, &i.tab.id))
        .collect();
    if arrivals.is_empty() {
        return false;
    }
    let listed: HashSet<String> = prev
        .windows
        .get(window)
        .map(|w| list_section(prev, w, profile).items)
        .unwrap_or_default()
        .iter()
        .map(|i| i.tab.pin_key().to_owned())
        .collect();
    arrivals.iter().any(|i| !listed.contains(i.tab.pin_key()))
}

fn files_a_pinned_page(prev: &BrowserState, x: &Section) -> bool {
    let was_pinned = |g: &GroupSpec| {
        let was = prev.groups.get(&g.group.id);
        was.is_some_and(|was| was.pinned)
    };
    x.items.iter().any(|i| {
        let folder = i.group.as_ref().and_then(|key| x.groups.get(key));
        folder.is_some_and(|g| !was_pinned(g)) && prev.in_pinned_container(i.tab.id.as_str())
    })
}

fn keep_arrivals(mut x: Section, prev: &BrowserState, window: &WindowId) -> (Section, bool) {
    let arrived = |i: &Item| moved_in(prev, window, &i.tab.id);
    let keys: HashSet<String> = x
        .items
        .iter()
        .filter(|i| arrived(i))
        .map(|i| i.tab.pin_key().to_owned())
        .collect();
    x.items
        .retain(|i| arrived(i) || !keys.contains(i.tab.pin_key()));
    let carried: Vec<(String, GroupSpec)> = x
        .own
        .iter()
        .filter(|g| {
            prev.groups
                .get(&g.id)
                .is_some_and(|was| was.window_id != *window)
        })
        .map(|g| {
            let parent = g
                .parent_id
                .as_ref()
                .and_then(|p| x.own.iter().find(|o| o.id == *p))
                .map(|p| p.pin_key().to_owned());
            let group = Arc::clone(g);
            (g.pin_key().to_owned(), GroupSpec { group, parent })
        })
        .collect();
    x.groups.extend(carried);
    (x, !keys.is_empty())
}

pub(super) fn place_copies(
    current: &[TabId],
    order: &[Item],
    placed: &[TabId],
    used: &HashSet<TabId>,
    local: impl Fn(&TabId) -> bool,
) -> Vec<TabId> {
    let slots: HashMap<_, _> = order
        .iter()
        .zip(placed)
        .map(|(item, id)| {
            let arrival = &item.tab.id;
            (if local(arrival) { arrival } else { id }, id)
        })
        .collect();
    let mut followers: HashMap<Option<&TabId>, Vec<TabId>> = HashMap::new();
    let mut anchor = None;
    for id in current {
        if let Some(&kept) = slots.get(id) {
            anchor = Some(kept);
        }
        if !used.contains(id) {
            followers.entry(anchor).or_default().push(id.clone());
        }
    }
    let mut ids = followers.remove(&None).unwrap_or_default();
    for id in placed {
        ids.push(id.clone());
        ids.extend(followers.remove(&Some(id)).unwrap_or_default());
    }
    ids
}

impl Tx<'_> {
    fn show_page_holder(&mut self, window: &WindowId, profile: &ProfileId, x: &Section) {
        let shown = self
            .s
            .windows
            .get(window)
            .and_then(|w| w.active_tab_ids.get(profile))
            .and_then(|id| x.items.iter().find(|i| i.tab.id == *id))
            .filter(|i| !i.tab.page.has_page());
        let holder = shown.and_then(|shown| {
            x.items
                .iter()
                .find(|i| i.tab.pin_key() == shown.tab.pin_key() && i.tab.page.has_page())
        });
        if let Some(holder) = holder {
            self.activate_in_place(&holder.tab.id);
        }
    }

    pub(super) fn dedupe_lists(
        &mut self,
        prev: &BrowserState,
        groups_by_profile: &IndexMap<ProfileId, Vec<WindowId>>,
    ) -> Deduplicated {
        self.join_folder_copies(prev);
        let mut out = Deduplicated::default();
        for (profile, ids) in groups_by_profile {
            for id in ids {
                let Some(w) = self.s.windows.get(id).cloned() else {
                    continue;
                };
                let x = list_section(self.s, &w, profile);
                if !has_duplicates(&x) {
                    continue;
                }
                self.show_page_holder(id, profile, &x);
                let (x, received) = keep_arrivals(x, prev, id);
                let list = (profile.clone(), id.clone());
                if received {
                    out.received.insert(list.clone());
                }
                out.changed.insert(list);
                let spec = union(std::slice::from_ref(&x), false);
                self.conform_list(id, profile, &spec, Leaving::KeepPages, None);
            }
        }
        out
    }
}
