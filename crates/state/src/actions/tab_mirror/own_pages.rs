use super::*;

pub(super) struct SharedPage {
    pub(super) shown: Arc<Tab>,
    pub(super) copies: Vec<Arc<Tab>>,
}

fn shows_page_of(copy: &Tab, shown: &Tab) -> bool {
    match &copy.page.kind {
        PageKind::Frozen { holder } => *holder == shown.id,
        _ => !copy.page.has_page() && copy.url == shown.url,
    }
}

pub(super) fn can_take_page_of(twin: &Tab, leaving: &Tab) -> bool {
    !twin.page.has_page()
        && (crate::tabs::is_blank_address(&twin.url) || shows_page_of(twin, leaving))
}

fn families_leaving_the_pins(s: &BrowserState, prev: &BrowserState) -> HashSet<String> {
    let pinned = groups::pinned_group_members(&s.groups);
    s.tabs
        .values()
        .filter(|t| t.pin.is_none() && !pinned.contains(&t.id))
        .filter(|t| prev.tabs.get(&t.id).is_some_and(|was| was.pin.is_some()))
        .map(|t| family_key(t))
        .collect()
}

pub(super) fn pages_of(
    mut family: Vec<Arc<Tab>>,
    rank: impl Fn(&Tab) -> usize,
    never_opened: impl Fn(&Tab) -> bool,
) -> Vec<SharedPage> {
    let mut pages = Vec::new();
    while let Some(shown) = family
        .iter()
        .find(|t| t.page.has_page())
        .or_else(|| family.iter().min_by_key(|t| rank(t)))
        .cloned()
    {
        family.retain(|t| t.id != shown.id);
        let (copies, others) = family
            .into_iter()
            .partition(|t: &Arc<Tab>| shows_page_of(t, &shown) || never_opened(t));
        pages.push(SharedPage { shown, copies });
        family = others;
    }
    pages
}

impl Tx<'_> {
    pub(super) fn give_each_page_its_own_key(
        &mut self,
        prev: &BrowserState,
        by_profile: &IndexMap<ProfileId, Vec<WindowId>>,
    ) {
        let turned_on = !shares_tabs(prev);
        let leaving = families_leaving_the_pins(self.s, prev);
        if !turned_on && leaving.is_empty() {
            return;
        }
        let was_untouched = |t: &Tab| {
            !t.page.has_page()
                && prev
                    .tabs
                    .get(&t.id)
                    .is_some_and(|was| pin_mirror::dropped_copies::is_untouched(was))
        };
        let member = ListMember::of(self.s);
        let mut families: IndexMap<String, Vec<Arc<Tab>>> = IndexMap::new();
        for (profile, windows) in by_profile {
            for w in windows.iter().filter_map(|id| self.s.windows.get(id)) {
                let listed = w.tab_ids.iter().filter_map(|id| self.s.tabs.get(id));
                for tab in listed.filter(|t| t.profile_id == *profile) {
                    if member.is_regular_tab(tab) {
                        families
                            .entry(family_key(tab))
                            .or_default()
                            .push(Arc::clone(tab));
                    }
                }
            }
        }
        let pinned_keys: HashSet<String> = self
            .s
            .tabs
            .values()
            .filter(|t| t.pin.is_some() || member.pinned_members.contains(&t.id))
            .map(|t| family_key(t))
            .collect();
        for (key, family) in families {
            if !turned_on && !leaving.contains(&key) {
                continue;
            }
            let may_keep_key = usize::from(!pinned_keys.contains(&key));
            for page in pages_of(family, |_| 0, was_untouched)
                .into_iter()
                .skip(may_keep_key)
            {
                self.part_from_family(&page);
            }
        }
    }

    pub(super) fn part_from_family(&mut self, page: &SharedPage) {
        self.with_own_keys(std::slice::from_ref(&page.shown.id));
        let key = self.s.tabs[&page.shown.id].pin_key().to_owned();
        for copy in &page.copies {
            let _ = self.edit_tab(&copy.id, Topics::TABS, false, |e| {
                e.pin_key = key_field(e.id.as_str(), &key);
            });
        }
    }
}
