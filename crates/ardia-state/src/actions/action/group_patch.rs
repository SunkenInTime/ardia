use super::*;
use crate::actions::pin_mirror::key_field;
use crate::closed::ClosedGroup;
use crate::groups::ClosedGroupInfo;
use crate::json::Fields;
use crate::split_origins::OriginGroup;
use std::collections::HashMap;
use std::sync::Arc;

const CLOSED_KEYS: &str = "pinKeys";
const CLOSED_KEY: &str = "pinKey";
const CLOSED_CHROMIUM_IDS: &str = "chromiumGroupIds";
const CHROMIUM_GROUP_ID: &str = "chromiumGroupId";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupPatch {
    pub chromium_group_id: Option<String>,
    pub name: Option<String>,
    pub icon: Option<Option<String>>,
    pub color: Option<Option<GroupColor>>,
    pub collapsed: Option<bool>,
    pub pinned: Option<bool>,
    pub shown_tab_ids: Option<Vec<TabId>>,
    pub auto_ungroup: Option<bool>,
}

impl GroupPatch {
    pub(crate) fn apply_to(self, group: &mut TabGroup) {
        if let Some(id) = self.chromium_group_id {
            group.set_chromium_group_id(id);
        }
        if let Some(name) = self.name {
            group.name = name.trim().to_owned();
        }
        if let Some(icon) = self.icon {
            group.icon = icon;
        }
        if let Some(color) = self.color {
            group.color = color;
        }
        if let Some(collapsed) = self.collapsed {
            group.collapsed = collapsed;
        }
        if let Some(auto_ungroup) = self.auto_ungroup {
            group.auto_ungroup = auto_ungroup;
        }
        if let Some(shown) = self.shown_tab_ids {
            group.shown_tab_ids = (!shown.is_empty()).then_some(shown);
        }
    }
}

type OpenCopies = HashMap<(ProfileId, String), Arc<TabGroup>>;

fn open_copies(groups: &groups::Groups) -> OpenCopies {
    let open = groups.values().filter(|g| !g.pinned);
    let key = |g: &TabGroup| (g.profile_id.clone(), g.pin_key().to_owned());
    open.map(|g| (key(g), Arc::clone(g))).collect()
}

fn rejoin(group: &mut TabGroup, key: &str, was_pinned: bool, open: &OpenCopies, ids: &IdGen) {
    let follows_parent = group.pinned && !was_pinned;
    let key = if follows_parent { group.pin_key() } else { key };
    let Some(copy) = open.get(&(group.profile_id.clone(), key.to_owned())) else {
        return;
    };
    if follows_parent {
        group.pin_key = Some(ids.group().to_string());
    } else {
        group.pin_key = key_field(group.id.as_str(), copy.pin_key());
        take_look(group, copy);
    }
}

fn take_look(group: &mut TabGroup, from: &TabGroup) {
    group.name = from.name.clone();
    group.icon = from.icon.clone();
    group.color = from.color;
}

impl Tx<'_> {
    pub(in crate::actions) fn share_look(&mut self, group: &GroupId) {
        let edited = self.s.groups.get(group).filter(|g| !g.pinned).cloned();
        let Some(edited) = edited.filter(|_| crate::tab_share::shares_tabs(self.s)) else {
            return;
        };
        let is_copy = |g: &&Arc<TabGroup>| {
            !g.pinned
                && g.id != edited.id
                && g.profile_id == edited.profile_id
                && g.pin_key() == edited.pin_key()
        };
        let copies = self.s.groups.values().filter(is_copy);
        let copies: Vec<GroupId> = copies.map(|g| g.id.clone()).collect();
        for id in copies {
            if let Some(copy) = self.group_mut(&id) {
                take_look(copy, &edited);
            }
        }
    }
}

impl ClosedGroupInfo {
    pub(in crate::actions) fn rejoin_open_copies(
        &self,
        group: &mut TabGroup,
        groups: &groups::Groups,
        ids: &IdGen,
    ) {
        let saved = self.extra.get(CLOSED_KEY).and_then(|key| key.as_str());
        let key = saved.unwrap_or(self.id.as_str());
        rejoin(group, key, self.pinned, &open_copies(groups), ids);
    }

    pub(in crate::actions) fn was_joined_with(&mut self, kept: &GroupId) {
        let was = std::mem::replace(&mut self.id, kept.clone());
        let key = self.extra.entry(CLOSED_KEY);
        key.or_insert_with(|| was.to_string().into());
    }
}

impl OriginGroup {
    pub(in crate::actions) fn give_key_back(
        &self,
        group: &mut TabGroup,
        groups: &groups::Groups,
        ids: &IdGen,
    ) {
        if group.pinned {
            group.pin_key = self.pin_key.clone();
        }
        if self.pinned {
            return;
        }
        let key = self.pin_key.as_deref().unwrap_or(self.id.as_str());
        rejoin(group, key, false, &open_copies(groups), ids);
    }

    pub(in crate::actions) fn was_joined_with(&mut self, kept: &GroupId) {
        let was = std::mem::replace(&mut self.id, kept.clone());
        self.pin_key.get_or_insert_with(|| was.to_string());
    }
}

impl TabGroup {
    pub fn info(&self) -> ClosedGroupInfo {
        let key = self.pin_key.as_ref();
        let key = key.map(|key| (CLOSED_KEY.to_owned(), key.clone().into()));
        ClosedGroupInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            icon: self.icon.clone(),
            color: self.color,
            pinned: self.pinned,
            auto_ungroup: self.auto_ungroup && self.pinned_opener_id.is_none(),
            extra: key.into_iter().collect(),
        }
    }

    pub(crate) fn reopened_id(taken: &groups::Groups, id: &GroupId, ids: &IdGen) -> GroupId {
        if taken.contains_key(id) {
            ids.group()
        } else {
            id.clone()
        }
    }

    pub(crate) fn closed_ids<'a>(
        groups: &groups::Groups,
        ids: impl Iterator<Item = &'a GroupId> + Clone,
    ) -> Fields {
        let mut extra = Self::closed_chromium_ids(groups, ids.clone());
        let keys: Fields = ids
            .filter_map(|id| {
                let key = groups.get(id)?.pin_key.as_ref()?;
                Some((id.to_string(), key.clone().into()))
            })
            .collect();
        if !keys.is_empty() {
            extra.insert(CLOSED_KEYS.into(), keys.into());
        }
        extra
    }

    pub(crate) fn id_restorer<'a>(
        groups: &groups::Groups,
        entry: &'a ClosedGroup,
        ids: &'a IdGen,
    ) -> impl FnMut(&mut TabGroup, &GroupId) + 'a {
        let mut restore_chromium_id = Self::chromium_id_restorer(groups, &entry.extra);
        let saved = entry
            .extra
            .get(CLOSED_KEYS)
            .and_then(|keys| keys.as_object());
        let open = open_copies(groups);
        move |group, original| {
            restore_chromium_id(group, original);
            let key = saved.and_then(|keys| keys.get(original.as_str())?.as_str());
            let key = key.unwrap_or(original.as_str());
            rejoin(group, key, entry.group.pinned, &open, ids);
        }
    }

    pub(crate) fn closed_chromium_ids<'a>(
        groups: &groups::Groups,
        ids: impl Iterator<Item = &'a GroupId>,
    ) -> Fields {
        let tokens: Fields = ids
            .filter_map(|id| {
                let token = groups.get(id)?.chromium_group_id()?;
                Some((id.to_string(), token.into()))
            })
            .collect();
        let mut extra = Fields::new();
        if !tokens.is_empty() {
            extra.insert(CLOSED_CHROMIUM_IDS.into(), tokens.into());
        }
        extra
    }

    pub(crate) fn chromium_id_restorer<'a>(
        groups: &groups::Groups,
        extra: &'a Fields,
    ) -> impl FnMut(&mut TabGroup, &GroupId) + 'a {
        let saved = extra
            .get(CLOSED_CHROMIUM_IDS)
            .and_then(|ids| ids.as_object());
        let mut claimed = HashSet::new();
        if saved.is_some() {
            for group in groups.values() {
                if let Some(token) = group.chromium_group_id() {
                    claimed.insert((group.profile_id.clone(), token.to_owned()));
                }
            }
        }
        move |group, original| {
            if let Some(token) = saved
                .and_then(|ids| ids.get(original.as_str()))
                .and_then(|id| id.as_str())
                && claimed.insert((group.profile_id.clone(), token.to_owned()))
            {
                group.set_chromium_group_id(token.to_owned());
            }
        }
    }

    pub fn chromium_group_id(&self) -> Option<&str> {
        self.extra.get(CHROMIUM_GROUP_ID)?.as_str()
    }

    pub(crate) fn set_chromium_group_id(&mut self, id: String) {
        self.extra.insert(CHROMIUM_GROUP_ID.into(), id.into());
    }
}
