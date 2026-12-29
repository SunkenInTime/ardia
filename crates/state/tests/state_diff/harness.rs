#![allow(dead_code)]

use serde_json::{Map, Value, json};
use state::actions::{Action, NewTab, ProfileLane, ProfilePatch, can_move_group};
use state::groups::innermost_group_of;
use state::ids::{GroupId, IdGen, ProfileId, SplitId, TabId, WindowId};
use state::model::{LiveItem, Millis, Orientation, TabPin};
use state::persistence::session::{LoadOptions, SessionData};
use state::state::BrowserState;
use state::store::BrowserStore;
use state::windows::WindowKind;
use std::collections::HashMap;

pub const T0: Millis = 1_795_624_452_665;
pub const START_URL: &str = "https://start.test/";
pub const OPS_TABLE: &str = include_str!("ops.json");

pub type EntriesHook = fn(&BrowserState, &str, &dyn Fn(char, &str) -> Option<String>) -> Value;

pub fn no_entries(_: &BrowserState, _: &str, _: &dyn Fn(char, &str) -> Option<String>) -> Value {
    Value::Null
}

const KINDS: [char; 5] = ['w', 't', 'g', 's', 'p'];

#[derive(Default)]
struct Labels {
    names: HashMap<char, HashMap<String, String>>,
    ids: HashMap<char, HashMap<String, String>>,
    next: HashMap<char, usize>,
    last_key: HashMap<String, String>,
}

impl Labels {
    fn assign(&mut self, kind: char, list: impl IntoIterator<Item = String>) {
        for id in list {
            let names = self.names.entry(kind).or_default();
            if names.contains_key(&id) {
                continue;
            }
            let n = self.next.entry(kind).or_default();
            let label = format!("{kind}{n}");
            *n += 1;
            names.insert(id.clone(), label.clone());
            self.ids.entry(kind).or_default().insert(label, id);
        }
    }

    fn reuse(&mut self, kind: char, id: String, label: String) {
        self.names
            .entry(kind)
            .or_default()
            .insert(id.clone(), label.clone());
        self.ids.entry(kind).or_default().insert(label, id);
    }

    fn name(&self, kind: char, id: &str) -> Option<String> {
        self.names.get(&kind).and_then(|m| m.get(id)).cloned()
    }

    fn label_or_unknown(&self, kind: char, id: &str) -> String {
        self.name(kind, id).unwrap_or_else(|| format!("{kind}?"))
    }

    fn id(&self, kind: char, label: Option<&Value>) -> Option<String> {
        let label = label?.as_str()?;
        self.ids.get(&kind).and_then(|m| m.get(label)).cloned()
    }
}

pub struct Replay {
    store: BrowserStore,
    labels: Labels,
    now: Millis,
    entries: EntriesHook,
}

fn by_label(a: &str, b: &str) -> std::cmp::Ordering {
    let num = |s: &str| s[1..].parse::<u64>().unwrap_or(u64::MAX);
    num(a).cmp(&num(b)).then_with(|| a.cmp(b))
}

fn sorted_object(mut rows: Vec<(String, Value)>) -> Value {
    rows.sort_by(|a, b| by_label(&a.0, &b.0));
    Value::Object(rows.into_iter().collect::<Map<_, _>>())
}

impl Replay {
    pub fn start(entries: EntriesHook) -> Replay {
        let state = BrowserState::from_session(SessionData::fresh(LoadOptions::default()), T0);
        let store = BrowserStore::in_memory(state, IdGen::with_launch("diff"));
        let mut replay = Replay {
            store,
            labels: Labels::default(),
            now: T0,
            entries,
        };
        let _ = replay.store.dispatch_at(
            Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: Some(START_URL.to_owned()),
                frame: None,
            },
            T0,
        );
        replay.commit_shown_pages();
        replay.relabel();
        replay
    }

    fn relabel(&mut self) {
        let s = self.store.snapshot();
        self.labels
            .assign('p', s.profile_order.iter().map(|p| p.to_string()));
        self.labels.assign(
            'w',
            s.window_order
                .iter()
                .filter(|w| s.windows.contains_key(*w))
                .map(|w| w.to_string()),
        );
        let mut at: HashMap<&TabId, usize> = HashMap::new();
        for w in s.window_order.iter() {
            if let Some(win) = s.windows.get(w) {
                for t in &win.tab_ids {
                    let next = at.len();
                    at.entry(t).or_insert(next);
                }
            }
        }
        let rank = |ids: &[&TabId]| {
            ids.iter()
                .filter_map(|t| at.get(*t).copied())
                .min()
                .unwrap_or(usize::MAX)
        };
        let mut tabs: Vec<&TabId> = s.tabs.keys().collect();
        tabs.sort_by_key(|t| at.get(*t).copied().unwrap_or(usize::MAX));
        let key_of = |t: &TabId| {
            s.tabs
                .get(t)
                .map(|tab| {
                    let pin = match &tab.pin {
                        Some(p) if p.is_tile() => "tile",
                        Some(_) => "row",
                        None => "",
                    };
                    format!("{}|{}|{pin}", tab.url, tab.profile_id)
                })
                .unwrap_or_default()
        };
        let mut dead: Vec<String> = self
            .labels
            .ids
            .get(&'t')
            .map(|m| {
                m.iter()
                    .filter(|(_, id)| !s.tabs.contains_key(id.as_str()))
                    .map(|(label, _)| label.clone())
                    .collect()
            })
            .unwrap_or_default();
        dead.sort_by(|a, b| by_label(a, b));
        for t in &tabs {
            if self.labels.name('t', t.as_str()).is_some() {
                continue;
            }
            let key = key_of(t);
            if let Some(at) = dead
                .iter()
                .position(|label| self.labels.last_key.get(label) == Some(&key))
            {
                let label = dead.remove(at);
                self.labels.reuse('t', t.to_string(), label);
            }
        }
        self.labels.assign('t', tabs.iter().map(|t| t.to_string()));
        for t in &tabs {
            if let Some(label) = self.labels.name('t', t.as_str()) {
                self.labels.last_key.insert(label, key_of(t));
            }
        }
        let members = |labels: &Labels, list: &[TabId]| {
            let mut names: Vec<String> = list
                .iter()
                .map(|t| labels.name('t', t.as_str()).unwrap_or_else(|| "?".into()))
                .collect();
            names.sort();
            names.join(",")
        };
        let mut groups: Vec<(String, usize, String)> = s
            .groups
            .iter()
            .map(|(id, g)| {
                (
                    id.to_string(),
                    rank(&g.tab_ids.iter().collect::<Vec<_>>()),
                    format!("{}|{}", g.pinned, members(&self.labels, &g.tab_ids)),
                )
            })
            .collect();
        groups.sort_by_key(|(_, r, _)| *r);
        self.revive('g', &groups, |id| s.groups.contains_key(id));
        let mut splits: Vec<(String, usize, String)> = s
            .splits
            .iter()
            .map(|(id, v)| {
                let panes = v.tab_ids();
                (
                    id.to_string(),
                    rank(&panes.iter().collect::<Vec<_>>()),
                    members(&self.labels, &panes),
                )
            })
            .collect();
        splits.sort_by_key(|(_, r, _)| *r);
        self.revive('s', &splits, |id| s.splits.contains_key(id));
    }

    fn revive(
        &mut self,
        kind: char,
        live: &[(String, usize, String)],
        alive: impl Fn(&str) -> bool,
    ) {
        let mut dead: Vec<String> = self
            .labels
            .ids
            .get(&kind)
            .map(|m| {
                m.iter()
                    .filter(|(_, id)| !alive(id.as_str()))
                    .map(|(label, _)| label.clone())
                    .collect()
            })
            .unwrap_or_default();
        dead.sort_by(|a, b| by_label(a, b));
        for (id, _, key) in live {
            if self.labels.name(kind, id).is_some() {
                continue;
            }
            if let Some(at) = dead
                .iter()
                .position(|label| self.labels.last_key.get(&format!("{kind}:{label}")) == Some(key))
            {
                let label = dead.remove(at);
                self.labels.reuse(kind, id.clone(), label);
            }
        }
        self.labels
            .assign(kind, live.iter().map(|(id, _, _)| id.clone()));
        for (id, _, key) in live {
            if let Some(label) = self.labels.name(kind, id) {
                self.labels
                    .last_key
                    .insert(format!("{kind}:{label}"), key.clone());
            }
        }
    }

    fn commit_shown_pages(&mut self) {
        let s = self.store.snapshot();
        let mut shown: Vec<TabId> = Vec::new();
        for win in s.windows.values() {
            if let Some(active) = win.active_tab() {
                shown.push(active.clone());
                if let Some(split) = s.split_of(active.as_str()) {
                    shown.extend(split.tab_ids());
                }
            }
        }
        for id in shown {
            let Some(tab) = s.tabs.get(&id) else { continue };
            if tab.url.is_empty()
                || tab.page.has_page()
                || matches!(tab.page.kind, state::model::PageKind::Frozen { .. })
            {
                continue;
            }
            let _ = self.store.dispatch_at(
                Action::UpdatePage {
                    tab: id.clone(),
                    update: state::actions::PageUpdate {
                        url: Some(tab.url.clone()),
                        ..Default::default()
                    },
                },
                self.now,
            );
        }
    }

    pub fn labels(&self) -> Value {
        let s = self.store.snapshot();
        let mut out = Map::new();
        for kind in KINDS {
            let mut live: Vec<String> = self
                .labels
                .ids
                .get(&kind)
                .map(|m| {
                    m.iter()
                        .filter(|(_, id)| exists(&s, kind, id))
                        .map(|(l, _)| l.clone())
                        .collect()
                })
                .unwrap_or_default();
            live.sort_by(|a, b| by_label(a, b));
            out.insert(kind.to_string(), json!(live));
        }
        Value::Object(out)
    }

    fn reduce_probe(&self, action: Action, window: &str) -> Value {
        let s = self.store.snapshot();
        match s.reduce(action, self.now, self.store.ids()) {
            Ok((next, _)) => self.active_name(&next, window),
            Err(e) => json!(format!("error:{e}")),
        }
    }

    fn active_name(&self, s: &BrowserState, window: &str) -> Value {
        if !s.windows.contains_key(window) {
            return json!("window-closed");
        }
        match s.active_tab(window) {
            Some(t) => json!(
                self.labels
                    .name('t', t.id.as_str())
                    .unwrap_or_else(|| "new".into())
            ),
            None => Value::Null,
        }
    }

    fn close_outcome(&self, s: &BrowserState, window: &WindowId) -> Value {
        let Some(active) = s.active_tab(window.as_str()).map(|t| t.id.clone()) else {
            return json!("none");
        };
        let action = Action::CloseTabs {
            tabs: vec![active.clone()],
            last_closes_window: !s.leaves_empty_window(&active),
        };
        self.reduce_probe(action, window.as_str())
    }

    pub fn project(&self) -> Value {
        let s = self.store.snapshot();
        let l = &self.labels;
        let tab = |id: &TabId| json!(l.label_or_unknown('t', id.as_str()));
        let lookup = |kind: char, id: &str| l.name(kind, id);
        let windows: Vec<Value> = s
            .window_order
            .iter()
            .filter_map(|w| s.windows.get(w))
            .map(|win| {
                let w = win.id.as_str();
                let pick = |index: Option<usize>| {
                    self.reduce_probe(
                        Action::SelectTabAt {
                            window: win.id.clone(),
                            index,
                        },
                        w,
                    )
                };
                let mut numbered: Vec<Value> = (0..9).map(|i| pick(Some(i))).collect();
                numbered.push(pick(None));
                let cycle = |delta| {
                    self.reduce_probe(
                        Action::CycleTab {
                            window: win.id.clone(),
                            delta,
                        },
                        w,
                    )
                };
                let actives: Vec<(String, Value)> = win
                    .active_tab_ids
                    .iter()
                    .map(|(p, t)| (l.label_or_unknown('p', p.as_str()), tab(t)))
                    .collect();
                json!({
                    "id": l.label_or_unknown('w', w),
                    "kind": serde_json::to_value(win.kind).unwrap_or(Value::Null),
                    "profile": l.label_or_unknown('p', win.profile_id.as_str()),
                    "order": order_by_profile(&s, &win.tab_ids, l),
                    "view": s.view_tabs(w, None).iter().map(|t| tab(&t.id)).collect::<Vec<_>>(),
                    "active": self.active_name(&s, w),
                    "actives": sorted_object(actives),
                    "next": cycle(1),
                    "prev": cycle(-1),
                    "numbered": numbered,
                    "close": self.close_outcome(&s, &win.id),
                    "entries": (self.entries)(&s, w, &lookup),
                })
            })
            .collect();
        let tabs: Vec<(String, Value)> = s
            .tabs
            .values()
            .map(|t| {
                let pin = t
                    .pin
                    .as_ref()
                    .map(|p| if p.is_tile() { "tile" } else { "row" });
                let group = innermost_group_of(&s.groups, t.id.as_str())
                    .map(|g| l.label_or_unknown('g', g.as_str()));
                (
                    l.label_or_unknown('t', t.id.as_str()),
                    json!({
                        "w": l.label_or_unknown('w', t.window_id.as_str()),
                        "p": l.label_or_unknown('p', t.profile_id.as_str()),
                        "pin": pin,
                        "group": group,
                        "asleep": t.page.is_asleep(),
                        "live": t.live_item.as_ref().map(|i| i.folder_id.clone()),
                        "url": t.url,
                    }),
                )
            })
            .collect();
        let groups: Vec<(String, Value)> = s
            .groups
            .values()
            .map(|g| {
                (
                    l.label_or_unknown('g', g.id.as_str()),
                    json!({
                        "w": l.label_or_unknown('w', g.window_id.as_str()),
                        "p": l.label_or_unknown('p', g.profile_id.as_str()),
                        "pinned": g.pinned,
                        "collapsed": g.collapsed,
                        "parent": g.parent_id.as_ref().map(|p| l.label_or_unknown('g', p.as_str())),
                        "tabs": g.tab_ids.iter().map(tab).collect::<Vec<_>>(),
                    }),
                )
            })
            .collect();
        let splits: Vec<(String, Value)> = s
            .splits
            .values()
            .map(|v| {
                (
                    l.label_or_unknown('s', v.id.as_str()),
                    json!({
                        "w": l.label_or_unknown('w', v.window_id.as_str()),
                        "panes": v.tab_ids().iter().map(tab).collect::<Vec<_>>(),
                    }),
                )
            })
            .collect();
        let profiles: Vec<Value> = s
            .profile_order
            .iter()
            .map(|p| {
                json!({
                    "id": l.label_or_unknown('p', p.as_str()),
                    "shareTopApps": s.profiles.get(p).is_some_and(|p| p.share_top_apps),
                })
            })
            .collect();
        json!({
            "profiles": profiles,
            "windows": windows,
            "tabs": sorted_object(tabs),
            "groups": sorted_object(groups),
            "splits": sorted_object(splits),
        })
    }

    fn tabs_of(&self, s: &BrowserState, list: Option<&Value>) -> Vec<TabId> {
        list.and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|l| self.labels.id('t', Some(l)))
                    .filter(|id| s.tabs.contains_key(id.as_str()))
                    .map(TabId::from)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn in_window_order(s: &BrowserState, mut tabs: Vec<TabId>) -> Vec<TabId> {
        let mut at: HashMap<&TabId, usize> = HashMap::new();
        for win in s.window_order.iter().filter_map(|w| s.windows.get(w)) {
            for t in &win.tab_ids {
                let next = at.len();
                at.entry(t).or_insert(next);
            }
        }
        tabs.sort_by_key(|t| at.get(t).copied().unwrap_or(usize::MAX));
        tabs
    }

    pub fn action(&self, op: &Value) -> Result<Option<Action>, String> {
        let s = self.store.snapshot();
        let l = &self.labels;
        let w = l
            .id('w', op.get("w"))
            .filter(|w| s.windows.contains_key(w.as_str()))
            .map(WindowId::from);
        let t = l
            .id('t', op.get("t"))
            .filter(|t| s.tabs.contains_key(t.as_str()))
            .map(TabId::from);
        let g = l
            .id('g', op.get("g"))
            .filter(|g| s.groups.contains_key(g.as_str()))
            .map(GroupId::from);
        let p = l
            .id('p', op.get("p"))
            .filter(|p| s.profiles.contains_key(p.as_str()))
            .map(ProfileId::from);
        let url = op.get("url").and_then(Value::as_str).map(str::to_owned);
        let flag = |key: &str| op.get(key).and_then(Value::as_bool).unwrap_or(false);
        let name = op.get("op").and_then(Value::as_str).unwrap_or_default();
        let found = |a: Option<Action>| Ok(a);
        match name {
            "openWindow" => found(Some(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url,
                frame: None,
            })),
            "closeWindow" => found(w.map(|window| Action::CloseWindow { window })),
            "newTab" => found(w.map(|window| {
                Action::NewTab {
                    window,
                    tab: NewTab {
                        url,
                        opener: l
                            .id('t', op.get("opener"))
                            .filter(|o| s.tabs.contains_key(o.as_str()))
                            .map(TabId::from),
                        background: flag("bg"),
                        ..NewTab::default()
                    },
                }
            })),
            "activate" => found(t.map(|tab| Action::ActivateTab { tab })),
            "navigate" => found(t.map(|tab| Action::Navigate {
                tab,
                input: url.unwrap_or_default(),
            })),
            "close" => found(t.map(|tab| Action::CloseTabs {
                last_closes_window: !s.leaves_empty_window(&tab),
                tabs: vec![tab],
            })),
            "pin" => {
                let pin = match op.get("as").and_then(Value::as_str) {
                    Some("row") => Some(TabPin::Row),
                    Some(_) => Some(TabPin::TILE),
                    None => None,
                };
                let same = |tab: &TabId| {
                    s.tabs.get(tab).is_some_and(|t| {
                        t.pin.as_ref().map(TabPin::is_tile) == pin.as_ref().map(TabPin::is_tile)
                    })
                };
                found(t.filter(|tab| !same(tab)).map(|tab| Action::PinTabs {
                    tabs: vec![tab],
                    pin,
                }))
            }
            "shareTopApps" => found(p.map(|profile| Action::UpdateProfile {
                profile,
                patch: ProfilePatch {
                    share_top_apps: Some(flag("on")),
                    ..ProfilePatch::default()
                },
            })),
            "group" => {
                let tabs = self.tabs_of(&s, op.get("ts"));
                found((!tabs.is_empty()).then(|| Action::GroupTabs {
                    tabs,
                    name: String::new(),
                    pinned: flag("pinned"),
                }))
            }
            "groupInside" => {
                let tabs = self.tabs_of(&s, op.get("ts"));
                found(g.filter(|_| !tabs.is_empty()).map(|_| Action::GroupTabs {
                    tabs,
                    name: String::new(),
                    pinned: false,
                }))
            }
            "newNestedGroup" => found(g.map(|parent| Action::NewNestedGroup { parent })),
            "nestGroup" => {
                let asked_parent = op.get("parent").is_some_and(|v| !v.is_null());
                let asked_before = op.get("before").is_some_and(|v| !v.is_null());
                let parent = l
                    .id('g', op.get("parent"))
                    .filter(|id| s.groups.contains_key(id.as_str()))
                    .map(GroupId::from);
                let before = l
                    .id('t', op.get("before"))
                    .filter(|id| s.tabs.contains_key(id.as_str()))
                    .map(TabId::from);
                let ok = (!asked_parent || parent.is_some()) && (!asked_before || before.is_some());
                found(
                    g.filter(|group| {
                        ok && can_move_group(&s.groups, group, before.as_ref(), parent.as_ref())
                    })
                    .map(|group| Action::MoveGroup {
                        group,
                        before,
                        pinned: flag("pinned"),
                        parent,
                    }),
                )
            }
            "addToGroup" => {
                let tabs = self.tabs_of(&s, op.get("ts"));
                found(
                    g.filter(|_| !tabs.is_empty())
                        .map(|group| Action::AddToGroup { group, tabs }),
                )
            }
            "leaveGroup" => {
                let tabs = self.tabs_of(&s, op.get("ts"));
                found((!tabs.is_empty()).then_some(Action::RemoveFromGroups { tabs }))
            }
            "ungroup" => found(g.map(|group| Action::Ungroup { group })),
            "collapse" | "pinGroup" => found(g.map(|group| Action::UpdateGroup {
                group,
                patch: state::actions::GroupPatch {
                    collapsed: (name == "collapse").then(|| flag("on")),
                    pinned: (name == "pinGroup").then(|| flag("on")),
                    ..Default::default()
                },
            })),
            "closeGroup" => found(g.map(|group| Action::CloseGroup { group })),
            "split" => {
                let tabs = self.tabs_of(&s, op.get("ts"));
                found((tabs.len() >= 2).then_some(Action::SplitTabs {
                    tabs,
                    orientation: Orientation::Horizontal,
                }))
            }
            "unsplit" => found(
                l.id('s', op.get("s"))
                    .filter(|id| s.splits.contains_key(id.as_str()))
                    .map(|id| Action::Unsplit {
                        split: SplitId::from(id),
                    }),
            ),
            "leaveSplit" => found(t.map(|tab| Action::RemoveFromSplit { tab })),
            "moveTabs" => {
                let tabs = Self::in_window_order(&s, self.tabs_of(&s, op.get("ts")));
                let before = l.id('t', op.get("before")).map(TabId::from);
                let Some(first) = tabs.first().and_then(|t| s.tabs.get(t)) else {
                    return Ok(None);
                };
                let window = first.window_id.clone();
                let list_tab = |id: &TabId| {
                    s.tabs.get(id).is_some_and(|tab| {
                        tab.window_id == window
                            && tab.profile_id == first.profile_id
                            && tab.pin.is_none()
                            && innermost_group_of(&s.groups, id.as_str()).is_none()
                    })
                };
                let ok = tabs.iter().all(list_tab)
                    && before
                        .as_ref()
                        .is_none_or(|b| list_tab(b) && !tabs.contains(b))
                    && tabs.iter().all(|t| s.split_of(t.as_str()).is_none());
                found(ok.then_some(Action::MoveTabs {
                    tabs,
                    window,
                    before,
                }))
            }
            "dropInProfile" => {
                let tabs = Self::in_window_order(&s, self.tabs_of(&s, op.get("ts")));
                let home = tabs
                    .first()
                    .and_then(|t| s.tabs.get(t))
                    .map(|t| t.profile_id.clone());
                let p = p.filter(|p| Some(p) != home.as_ref());
                let before = l
                    .id('t', op.get("before"))
                    .filter(|b| s.tabs.contains_key(b.as_str()))
                    .map(TabId::from);
                if before.as_ref().is_some_and(|b| tabs.contains(b)) {
                    return Ok(None);
                }
                let lane = match op.get("lane").and_then(Value::as_str) {
                    Some("row") => Some(ProfileLane::Row),
                    Some("tile") => Some(ProfileLane::Tile),
                    Some("group") => g.map(|g| ProfileLane::List(Some(g))),
                    _ => Some(ProfileLane::List(None)),
                };
                found(match (p, lane) {
                    (Some(profile), Some(lane)) if !tabs.is_empty() => {
                        Some(Action::DropTabsInProfile {
                            tabs,
                            profile,
                            before,
                            lane,
                        })
                    }
                    _ => None,
                })
            }
            "moveToProfile" => found(match (t, p) {
                (Some(tab), Some(profile)) => Some(Action::MoveTabsToProfile {
                    tabs: vec![tab],
                    profile,
                    before: None,
                    background: false,
                }),
                _ => None,
            }),
            "createProfile" => found(Some(Action::CreateProfile {
                name: op
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("P")
                    .to_owned(),
                color: None,
                icon: None,
            })),
            "switchProfile" => found(match (w, p) {
                (Some(window), Some(profile)) => Some(Action::SwitchProfile { window, profile }),
                _ => None,
            }),
            "live" => found(t.map(|tab| {
                Action::SetTabLiveItem {
                    tab,
                    live_item: Some(LiveItem {
                        folder_id: op
                            .get("folder")
                            .and_then(Value::as_str)
                            .unwrap_or("f")
                            .to_owned(),
                        item_id: format!(
                            "item-{}",
                            op.get("t").and_then(Value::as_str).unwrap_or_default()
                        ),
                        completed: false,
                    }),
                    home: None,
                }
            })),
            "unlive" => found(t.map(|tab| Action::SetTabLiveItem {
                tab,
                live_item: None,
                home: None,
            })),
            "sleep" => found(t.map(|tab| Action::SleepTabs { tabs: vec![tab] })),
            "next" | "prev" => found(w.map(|window| Action::CycleTab {
                window,
                delta: if name == "next" { 1 } else { -1 },
            })),
            "selectTab" => found(w.map(|window| {
                Action::SelectTabAt {
                    window,
                    index: op
                        .get("n")
                        .and_then(Value::as_u64)
                        .map(|n| usize::try_from(n.saturating_sub(1)).unwrap_or(0)),
                }
            })),
            other => Err(format!("unmapped op {other}")),
        }
    }

    pub fn step(&mut self, op: &Value, index: usize) -> String {
        self.now = T0 + (index as Millis + 1) * 1000;
        let status = match self.action(op) {
            Err(e) => e,
            Ok(None) => "skip".into(),
            Ok(Some(action)) => {
                let status = match self.store.dispatch_at(action, self.now) {
                    Ok(_) => "ok".into(),
                    Err(e) => format!("error:{e}"),
                };
                self.commit_shown_pages();
                status
            }
        };
        self.relabel();
        status
    }
}

fn order_by_profile(s: &BrowserState, ids: &[TabId], l: &Labels) -> Value {
    let mut rows: Vec<(String, Value)> = Vec::new();
    let mut seen: Vec<&ProfileId> = Vec::new();
    for t in ids.iter().filter_map(|id| s.tabs.get(id)) {
        if seen.contains(&&t.profile_id) {
            continue;
        }
        seen.push(&t.profile_id);
        let list: Vec<Value> = ids
            .iter()
            .filter(|id| {
                s.tabs
                    .get(*id)
                    .is_some_and(|x| x.profile_id == t.profile_id)
            })
            .map(|id| json!(l.label_or_unknown('t', id.as_str())))
            .collect();
        rows.push((
            l.label_or_unknown('p', t.profile_id.as_str()),
            Value::Array(list),
        ));
    }
    sorted_object(rows)
}

fn exists(s: &BrowserState, kind: char, id: &str) -> bool {
    match kind {
        'w' => s.windows.contains_key(id),
        't' => s.tabs.contains_key(id),
        'g' => s.groups.contains_key(id),
        's' => s.splits.contains_key(id),
        _ => s.profiles.contains_key(id),
    }
}

pub fn run(ops: &[Value], entries: EntriesHook) -> Vec<Value> {
    let mut replay = Replay::start(entries);
    let mut steps = vec![json!({ "op": "start", "status": "ok", "proj": replay.project() })];
    for (i, op) in ops.iter().enumerate() {
        let status = replay.step(op, i);
        steps.push(json!({
            "op": op.get("op").cloned().unwrap_or(Value::Null),
            "status": status,
            "proj": replay.project(),
        }));
    }
    steps
}

pub fn run_batch(input: &str, entries: EntriesHook) -> String {
    let batch: Value = serde_json::from_str(input).expect("a JSON batch");
    let out: Vec<Value> = batch
        .as_array()
        .map(|seqs| {
            seqs.iter()
                .map(|seq| {
                    let ops = seq.as_array().cloned().unwrap_or_default();
                    Value::Array(run(&ops, entries))
                })
                .collect()
        })
        .unwrap_or_default();
    serde_json::to_string(&out).expect("serialisable steps")
}

pub fn table_ops() -> Vec<String> {
    let table: Value = serde_json::from_str(OPS_TABLE).expect("ops.json parses");
    table["ops"]
        .as_object()
        .map(|ops| ops.keys().cloned().collect())
        .unwrap_or_default()
}

pub fn at<'a>(steps: &'a [Value], step: usize, path: &str) -> &'a Value {
    path.split('.')
        .fold(&steps[step]["proj"], |v, key| match key.parse::<usize>() {
            Ok(i) => &v[i],
            Err(_) => &v[key],
        })
}

pub fn ops(text: &str) -> Vec<Value> {
    serde_json::from_str(text).expect("ops parse")
}

impl Replay {
    pub fn store(&self) -> &BrowserStore {
        &self.store
    }

    pub fn now(&self) -> Millis {
        self.now
    }

    pub fn id_of(&self, kind: char, label: &str) -> Option<String> {
        self.labels.id(kind, Some(&Value::from(label)))
    }

    pub fn label_of(&self, kind: char, id: &str) -> String {
        self.labels.label_or_unknown(kind, id)
    }

    pub fn settle(&mut self) {
        self.commit_shown_pages();
        self.relabel();
    }
}
