use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ardia_state::actions::same_address;
use ardia_state::groups::TabGroup;
use ardia_state::sync_engine::IndexMap;
use ardia_state::sync_engine::scope::ApplyRecords;
use ardia_state::tabs::{Tab, app_new_tab_address};
use ardia_state::{BrowserState, ProfileId, TabId};
use serde_json::Value;

use super::tree::Tree;
use super::{
    PIN_GROUP, PIN_HOME, PIN_NEST_GROUP, PIN_NEST_TAB, PIN_TAB, new_group_id, new_tab_id,
    synced_home,
};

pub(super) struct Ids<'a> {
    visible: &'a IndexMap<String, Value>,
    records: &'a ApplyRecords<'a>,
    tree: Tree<'a>,
    pub(super) tab_of_key: HashMap<String, String>,
    pub(super) group_of_key: HashMap<String, String>,
    pub(super) key_of_local: [HashMap<String, String>; 2],
}

impl<'a> Ids<'a> {
    pub(super) fn new(visible: &'a IndexMap<String, Value>, records: &'a ApplyRecords<'a>) -> Self {
        Ids {
            visible,
            records,
            tree: tree_of(visible),
            tab_of_key: HashMap::new(),
            group_of_key: HashMap::new(),
            key_of_local: Default::default(),
        }
    }

    fn was_removed(&self, prefixes: &[&str], key: &str) -> bool {
        let names = || prefixes.iter().map(|prefix| format!("{prefix}{key}"));
        names().any(|name| self.records.known(&name))
            && !names().any(|name| self.visible.contains_key(&name))
    }

    fn arrives_with(&self, prefixes: &[&str], key: &str, field: &str) -> Option<&str> {
        let mut names = prefixes.iter().map(|prefix| format!("{prefix}{key}"));
        let value = names.find_map(|name| self.visible.get(&name))?;
        value.get(field).and_then(Value::as_str)
    }

    pub(super) fn address_of(&self, key: &str) -> Option<String> {
        let page = self.arrives_with(&[PIN_TAB], key, "u");
        let is_in_folder = !self.folders_around(key).is_empty();
        let saved = self.records.record(&format!("{PIN_HOME}{key}"));
        let saved = synced_home(saved.map(|record| &record.v)).filter(|_| is_in_folder);
        saved.or_else(|| page.map(|page| app_new_tab_address(page.to_owned())))
    }

    pub(super) fn is_back_on(&self, key: &str, url: &str) -> bool {
        self.is_back(key) && !self.shows_another_page(key, url)
    }

    pub(super) fn is_back(&self, key: &str) -> bool {
        self.arrives_with(&[PIN_TAB], key, "u").is_some()
    }

    pub(super) fn stays_in_its_group(&self, s: &BrowserState, key: &str, tab: &TabId) -> bool {
        let Some(folder) = self.arrives_with(&[PIN_TAB], key, "g") else {
            return false;
        };
        let names = [PIN_GROUP, PIN_NEST_GROUP].map(|prefix| format!("{prefix}{folder}"));
        let is_listed = names.iter().any(|name| self.visible.contains_key(name));
        let mut left = s
            .groups
            .values()
            .filter(|g| !g.pinned && g.pin_key() == folder);
        !is_listed && left.any(|g| g.tab_ids.contains(tab))
    }

    pub(super) fn gets_a_new_tab(&mut self, key: &str) {
        self.local(false, true, key);
    }

    pub(super) fn shows_another_page(&self, key: &str, url: &str) -> bool {
        let page = self.arrives_with(&[PIN_TAB], key, "u");
        page.is_some_and(|page| !same_address(page, url)) && !self.is_at(key, url)
    }

    fn is_at(&self, key: &str, home: &str) -> bool {
        let home = app_new_tab_address(home.to_owned());
        let address = self.address_of(key);
        address.is_some_and(|address| same_address(&home, &address))
    }

    fn is_another_pin(&self, held: &Tab, key: &str) -> bool {
        held.pin_key() != key
            && !self.was_removed(&[PIN_TAB], held.pin_key())
            && !self.is_at(key, held.pin_home())
    }

    pub(super) fn name_of(&self, folder: &str) -> Option<&str> {
        let is_nested = self.tree.parent(folder).is_some();
        let order = if is_nested {
            [PIN_NEST_GROUP, PIN_GROUP]
        } else {
            [PIN_GROUP, PIN_NEST_GROUP]
        };
        self.arrives_with(&order, folder, "n")
    }

    fn is_another_folder(&self, s: &BrowserState, held: &TabGroup, key: &str) -> bool {
        let folders = [PIN_GROUP, PIN_NEST_GROUP];
        held.pin_key() != key
            && !self.was_removed(&folders, held.pin_key())
            && self.name_of(key) != Some(held.name.as_str())
            && !self.shares_a_page(s, held, key)
    }

    pub(super) fn folders_around(&self, page: &str) -> Vec<&str> {
        let outer = self.arrives_with(&[PIN_TAB], page, "g");
        let inner = self.arrives_with(&[PIN_NEST_TAB], page, "g");
        let root = |folder: Option<&str>| folder.and_then(|folder| self.tree.root(folder));
        let has_one_root = root(inner).is_some() && root(inner) == root(outer);
        let folder = if has_one_root { inner } else { outer };
        folder.map_or_else(Vec::new, |folder| self.tree.shown_around(folder))
    }

    fn shares_a_page(&self, s: &BrowserState, held: &TabGroup, key: &str) -> bool {
        let tabs = held.tab_ids.iter().filter_map(|id| s.tabs.get(id));
        let homes = tabs.map(|t| app_new_tab_address(t.pin_home().to_owned()));
        let homes: Vec<String> = homes.collect();
        let pages = self
            .visible
            .keys()
            .filter_map(|name| name.strip_prefix(PIN_TAB));
        let inside = pages.filter(|page| self.folders_around(page).contains(&key));
        let mut addresses = inside.filter_map(|page| self.address_of(page));
        addresses.any(|address| homes.iter().any(|home| same_address(home, &address)))
    }

    fn local(&mut self, groups: bool, taken: bool, key: &str) -> String {
        let map = if groups {
            &mut self.group_of_key
        } else {
            &mut self.tab_of_key
        };
        let id = match (taken, groups) {
            (true, true) => new_group_id().to_string(),
            (true, false) => new_tab_id().to_string(),
            (false, _) => key.to_owned(),
        };
        map.insert(key.to_owned(), id.clone());
        if id != key {
            self.key_of_local[usize::from(groups)].insert(id.clone(), key.to_owned());
        }
        id
    }

    pub(super) fn key_of<'b>(&'b self, groups: bool, id: &'b str) -> &'b str {
        self.key_of_local[usize::from(groups)]
            .get(id)
            .map_or(id, String::as_str)
    }
}

fn tree_of(visible: &IndexMap<String, Value>) -> Tree<'_> {
    let mut parents: HashMap<&str, Option<&str>> = HashMap::new();
    for (name, look) in visible {
        if let Some(key) = name.strip_prefix(PIN_GROUP) {
            parents.entry(key).or_default();
        } else if let Some(key) = name.strip_prefix(PIN_NEST_GROUP) {
            let parent = look.get("p").and_then(Value::as_str);
            parents.insert(key, parent.filter(|parent| *parent != key));
        }
    }
    let live: HashSet<&str> = parents.keys().copied().collect();
    for parent in parents.values_mut() {
        *parent = parent.filter(|parent| live.contains(parent));
    }
    Tree::of(&parents, |key| key)
}

pub(super) fn tid(ids: &mut Ids, s: &BrowserState, profile: &ProfileId, key: &str) -> String {
    if let Some(known) = ids.tab_of_key.get(key) {
        return known.clone();
    }
    let is_other = |t: &Arc<Tab>| t.profile_id != *profile || ids.is_another_pin(t, key);
    let taken = s.tabs.get(key).is_some_and(is_other);
    ids.local(false, taken, key)
}

pub(super) fn gid(ids: &mut Ids, s: &BrowserState, profile: &ProfileId, key: &str) -> String {
    if let Some(known) = ids.group_of_key.get(key) {
        return known.clone();
    }
    let is_other = |g: &Arc<TabGroup>| {
        g.profile_id != *profile || !g.pinned || ids.is_another_folder(s, g, key)
    };
    let taken = s.groups.get(key).is_some_and(is_other);
    ids.local(true, taken, key)
}
