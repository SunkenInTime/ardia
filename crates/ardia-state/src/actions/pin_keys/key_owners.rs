use super::super::pin_mirror::key_field;
use super::*;
use crate::pin_share::is_top_app;
use crate::tab_share::shares_tabs;

type Family = (ProfileId, String);

trait Keyed {
    fn id(&self) -> &str;
    fn family(&self) -> Family;
}

impl Keyed for Tab {
    fn id(&self) -> &str {
        self.id.as_str()
    }

    fn family(&self) -> Family {
        (self.profile_id.clone(), self.pin_key().to_owned())
    }
}

impl Keyed for TabGroup {
    fn id(&self) -> &str {
        self.id.as_str()
    }

    fn family(&self) -> Family {
        (self.profile_id.clone(), self.pin_key().to_owned())
    }
}

struct Holder<T> {
    item: Arc<T>,
    pinned: bool,
    had_key: bool,
    in_other_profiles: bool,
}

fn families_of<T: Keyed>(
    items: impl Iterator<Item = Holder<T>>,
    asked: &HashSet<Family>,
) -> IndexMap<Family, Vec<Holder<T>>> {
    let mut families: IndexMap<Family, Vec<Holder<T>>> = IndexMap::new();
    for holder in items {
        let family = holder.item.family();
        if asked.contains(&family) {
            families.entry(family).or_default().push(holder);
        }
    }
    families.retain(|_, holders| holders.len() > 1);
    families
}

fn without_the_owner<T: Keyed>(holders: Vec<Holder<T>>, open_is_shared: bool) -> Vec<Vec<Arc<T>>> {
    let (pins, open): (Vec<_>, Vec<_>) = holders.into_iter().partition(|h| h.pinned);
    let mut entries = vec![pins];
    if open_is_shared {
        entries.push(open);
    } else {
        entries.extend(open.into_iter().map(|h| vec![h]));
    }
    entries.retain(|copies| !copies.is_empty());
    let rank = |copies: &Vec<Holder<T>>| {
        (
            copies.iter().any(|h| h.in_other_profiles),
            copies.iter().any(|h| h.had_key),
            copies.iter().any(|h| h.pinned),
        )
    };
    let owner = (0..entries.len()).rev().max_by_key(|i| rank(&entries[*i]));
    if let Some(owner) = owner {
        entries.remove(owner);
    }
    let items = |copies: Vec<Holder<T>>| copies.into_iter().map(|h| h.item).collect();
    entries.into_iter().map(items).collect()
}

fn explicit_keys(s: &BrowserState) -> HashSet<(&ProfileId, &str)> {
    let tabs = s.tabs.values();
    tabs.filter_map(|t| Some((&t.profile_id, t.pin_key.as_deref()?)))
        .collect()
}

fn free_key<T: Keyed>(
    copies: &[Arc<T>],
    profile: &ProfileId,
    used: &mut HashSet<Family>,
    fresh: impl FnOnce() -> String,
) -> String {
    let own = copies.iter().map(|copy| copy.id().to_owned());
    let mut own = own.filter(|id| !used.contains(&(profile.clone(), id.clone())));
    let key = own.next().unwrap_or_else(fresh);
    used.insert((profile.clone(), key.clone()));
    key
}

impl Tx<'_> {
    pub(in crate::actions) fn settle_keys(&mut self, prev: &BrowserState) {
        self.unshare_tabs(prev);
        self.keep_keys_apart(prev);
    }

    pub(in crate::actions) fn settle_pins_at_load(&mut self, empty: &BrowserState) {
        self.settle_pins(empty, &HashSet::new());
        self.keep_keys_apart(empty);
    }

    fn stopped_sharing(&self, prev: &BrowserState) -> bool {
        shares_tabs(prev) && !shares_tabs(self.s)
    }

    fn keep_keys_apart(&mut self, prev: &BrowserState) {
        let same_groups = Arc::ptr_eq(&self.s.groups, &prev.groups);
        let same_tabs = Arc::ptr_eq(&self.s.tabs, &prev.tabs);
        if same_groups && same_tabs && !self.stopped_sharing(prev) {
            return;
        }
        if !same_groups {
            self.keep_group_keys_apart(prev);
        }
        self.keep_tab_keys_apart(prev, same_groups);
    }

    fn keep_group_keys_apart(&mut self, prev: &BrowserState) {
        let is_same = |was: &TabGroup, now: &TabGroup| was.family() == now.family();
        let was = |g: &TabGroup| prev.groups.get(&g.id).filter(|was| is_same(was, g));
        let asked: HashSet<Family> = self
            .s
            .groups
            .values()
            .filter(|g| was(g).is_none_or(|was| was.pinned != g.pinned))
            .map(|g| g.family())
            .collect();
        if asked.is_empty() {
            return;
        }
        let from_sync = crate::sync_writes::writing_from_sync();
        let holders = self.s.groups.values().map(|g| Holder {
            item: Arc::clone(g),
            pinned: g.pinned,
            had_key: !from_sync && was(g).is_some(),
            in_other_profiles: false,
        });
        let families = families_of(holders, &asked);
        if families.is_empty() {
            return;
        }
        let mut used: HashSet<Family> = self.s.groups.values().map(|g| g.family()).collect();
        for ((profile, _), holders) in families {
            for copies in without_the_owner(holders, shares_tabs(self.s)) {
                let key = free_key(&copies, &profile, &mut used, || {
                    self.ids.group().to_string()
                });
                for copy in &copies {
                    if let Some(g) = self.group_mut(&copy.id) {
                        g.pin_key = key_field(copy.id.as_str(), &key);
                    }
                }
            }
        }
    }

    fn keep_tab_keys_apart(&mut self, prev: &BrowserState, same_groups: bool) {
        let is_same = |was: &Tab, now: &Tab| {
            was.profile_id == now.profile_id && was.pin_key() == now.pin_key()
        };
        let was = |t: &Tab| prev.tabs.get(&t.id).filter(|was| is_same(was, t));
        let keys_of_others = std::cell::OnceCell::new();
        let is_key_of_another = |t: &Tab| {
            keys_of_others
                .get_or_init(|| explicit_keys(self.s))
                .contains(&(&t.profile_id, t.id.as_str()))
        };
        let takes_part = |t: &Tab| match was(t) {
            Some(was) => was.pin.is_some() != t.pin.is_some(),
            None => t.pin_key.is_some() || prev.tabs.contains_key(&t.id) || is_key_of_another(t),
        };
        let mut ids = crate::state::changed_tab_ids(&self.s.tabs, &prev.tabs);
        ids.retain(|id| self.s.tabs.get(id).is_some_and(|t| takes_part(t)));
        if self.stopped_sharing(prev) {
            ids.extend(self.s.tabs.values().map(|t| t.id.clone()));
        }
        if ids.is_empty() && same_groups {
            return;
        }
        let members = groups::pinned_group_members(&self.s.groups);
        if !same_groups {
            let before = groups::pinned_group_members(&prev.groups);
            ids.extend(members.symmetric_difference(&before).cloned());
        }
        let asked: HashSet<Family> = ids
            .iter()
            .filter_map(|id| self.s.tabs.get(id))
            .map(|t| t.family())
            .collect();
        if asked.is_empty() {
            return;
        }
        let shares_top_apps = |t: &Tab| {
            let profile = self.s.profiles.get(&t.profile_id);
            is_top_app(t) && profile.is_some_and(|p| p.share_top_apps)
        };
        let from_sync = crate::sync_writes::writing_from_sync();
        let holders = self.s.tabs.values().map(|t| Holder {
            item: Arc::clone(t),
            pinned: t.pin.is_some() || members.contains(&t.id),
            had_key: !from_sync && was(t).is_some(),
            in_other_profiles: shares_top_apps(t),
        });
        let families = families_of(holders, &asked);
        if families.is_empty() {
            return;
        }
        let mut used: HashSet<Family> = self.s.tabs.values().map(|t| t.family()).collect();
        for ((profile, _), holders) in families {
            for copies in without_the_owner(holders, shares_tabs(self.s)) {
                let key = free_key(&copies, &profile, &mut used, || self.ids.tab().to_string());
                for copy in &copies {
                    let _ = self.edit_tab(&copy.id, Topics::TABS, false, |t| {
                        t.pin_key = key_field(t.id.as_str(), &key);
                    });
                }
            }
        }
    }
}
