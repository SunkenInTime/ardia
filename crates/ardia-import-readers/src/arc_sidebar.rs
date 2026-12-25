use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::{Map, Value};

use super::{ImportedTab, PinNode, SPLIT_ROLE, SpaceSuggestion, hex};

pub const SIDEBAR_BYTES: u64 = 64 << 20;
pub const SIDEBAR_FILE: &str = "StorableSidebar.json";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArcSidebar {
    pub spaces: Vec<SpaceSuggestion>,
    pub favorites: HashMap<String, Vec<ImportedTab>>,
    pub icon_items: HashMap<String, String>,
}

pub fn bounded_read(file: &Path, within: &Path, limit: u64) -> Option<Vec<u8>> {
    let root = within.canonicalize().ok()?;
    crate::pulse::beat();
    let crate::opened_file::Opened::File(opened, meta) =
        crate::opened_file::open(file, crate::opened_file::Links::Refuse)
    else {
        return None;
    };
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    if !crate::opened_file::opened_path(&opened)?.starts_with(&root) {
        return None;
    }
    crate::read_opened(opened, limit).ok()
}

pub fn load(arc_folder: &Path) -> Option<ArcSidebar> {
    bounded_read(&arc_folder.join(SIDEBAR_FILE), arc_folder, SIDEBAR_BYTES)
        .and_then(|data| parse(&data).ok())
}

fn objects(value: Option<&Value>) -> Vec<&Map<String, Value>> {
    value
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

fn pairs(value: Option<&Value>) -> Vec<(&Value, &Value)> {
    let list = value
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    list.as_chunks::<2>()
        .0
        .iter()
        .map(|[a, b]| (a, b))
        .collect()
}

fn main_container(containers: &[Value]) -> Option<&Map<String, Value>> {
    let empty = Map::new();
    let boxes: Vec<&Map<String, Value>> = containers
        .iter()
        .map(|c| c.as_object().unwrap_or(&empty))
        .collect();
    let holds = |i: usize| boxes[i].contains_key("spaces") || boxes[i].contains_key("items");
    let after = |i: usize, marker: &str| i > 0 && boxes[i - 1].contains_key(marker);
    let index = (0..boxes.len())
        .find(|i| holds(*i) && after(*i, "global"))
        .or_else(|| (0..boxes.len()).find(|i| holds(*i) && !after(*i, "littleBrowser")))?;
    containers[index].as_object()
}

fn profile_directory(value: &Value) -> Option<String> {
    let d = value.as_object()?;
    if d.contains_key("default") {
        return Some("Default".into());
    }
    d.get("custom")?
        .get("_0")?
        .get("directoryBasename")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn container_ids(space: &Map<String, Value>) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let mut add = |key: &str, id: &str| {
        let list = out.entry(key.to_owned()).or_default();
        if !list.iter().any(|known| known == id) {
            list.push(id.to_owned());
        }
    };
    for (label, value) in pairs(space.get("newContainerIDs")) {
        if let (Some(id), Some(key)) = (
            value.as_str(),
            label.as_object().and_then(|d| d.keys().next()),
        ) {
            add(key, id);
        }
    }
    for (label, value) in pairs(space.get("containerIDs")) {
        if let (Some(key), Some(id)) = (label.as_str(), value.as_str()) {
            add(key, id);
        }
    }
    out
}

fn custom_title(item: &Map<String, Value>) -> Option<String> {
    item.get("title")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn tab(item: &Map<String, Value>, pinned: bool) -> Option<ImportedTab> {
    let tab = item.get("data")?.get("tab")?;
    let url = tab.get("savedURL")?.as_str().filter(|u| !u.is_empty())?;
    Some(ImportedTab {
        url: url.to_owned(),
        title: tab
            .get("savedTitle")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        pinned,
        custom_title: custom_title(item),
        last_active: tab
            .get("timeLastActiveAt")
            .and_then(Value::as_f64)
            .map(|t| (t + 978_307_200.0) * 1000.0)
            .filter(|ms| ms.is_finite()),
        ..ImportedTab::default()
    })
}

fn live_folder_role(list: Option<&Value>) -> Option<&'static str> {
    let live = list?.get("automaticLiveFolderData")?;
    let text = serde_json::to_string(&[live]).ok()?.to_lowercase();
    if text.contains("bitbucket") {
        return Some("liveBitbucketPullRequests");
    }
    text.contains("github").then_some("liveGitHubPullRequests")
}

struct Items<'a> {
    by_id: HashMap<&'a str, &'a Map<String, Value>>,
    adopted: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> Items<'a> {
    fn new(list: &[&'a Map<String, Value>]) -> Self {
        let mut by_id = HashMap::new();
        let mut order = Vec::new();
        for item in list {
            let Some(id) = item.get("id").and_then(Value::as_str) else {
                continue;
            };
            if by_id.insert(id, *item).is_none() {
                order.push(id);
            }
        }
        let mut adopted: HashMap<&str, Vec<&str>> = HashMap::new();
        for id in order {
            if let Some(parent) = by_id[id].get("parentID").and_then(Value::as_str)
                && parent != id
                && by_id.contains_key(parent)
            {
                adopted.entry(parent).or_default().push(id);
            }
        }
        Items { by_id, adopted }
    }

    fn get(&self, id: &str) -> Option<&'a Map<String, Value>> {
        self.by_id.get(id).copied()
    }

    fn listed(&self, id: &str) -> Vec<&'a str> {
        let mut seen = HashSet::new();
        self.get(id)
            .and_then(|item| item.get("childrenIds"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|child| self.by_id.get_key_value(child).map(|(k, _)| *k))
            .filter(|child| seen.insert(*child))
            .collect()
    }

    fn children(&self, id: &str) -> Vec<&'a str> {
        let mut listed = self.listed(id);
        let known: HashSet<&str> = listed.iter().copied().collect();
        listed.extend(
            self.adopted
                .get(id)
                .into_iter()
                .flatten()
                .filter(|c| !known.contains(*c)),
        );
        listed
    }
}

fn is_split(item: &Map<String, Value>) -> bool {
    item.get("data").and_then(|d| d.get("splitView")).is_some()
}

fn folder(title: String, children: Vec<PinNode>, role: Option<&str>) -> PinNode {
    PinNode {
        title,
        children,
        role: role.map(str::to_owned),
        ..PinNode::default()
    }
}

fn tree<'a>(
    id: &'a str,
    items: &Items<'a>,
    seen: &mut HashSet<&'a str>,
    depth: usize,
) -> Vec<PinNode> {
    if depth >= 64 || items.get(id).is_none() || !seen.insert(id) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for child in items.children(id) {
        let Some(item) = items.get(child) else {
            continue;
        };
        let list = item.get("data").and_then(|d| d.get("list"));
        if let Some(t) = tab(item, true) {
            if !seen.insert(child) {
                continue;
            }
            out.push(PinNode {
                title: t.custom_title.clone().unwrap_or_else(|| t.title.clone()),
                url: Some(t.url),
                page_title: t.custom_title.is_some().then_some(t.title),
                ..PinNode::default()
            });
        } else if let Some(role) = live_folder_role(list) {
            if !seen.insert(child) {
                continue;
            }
            out.push(folder(
                custom_title(item).unwrap_or_else(|| "Pull Requests".into()),
                Vec::new(),
                Some(role),
            ));
        } else if list.is_some() {
            if depth + 1 >= 64 || seen.contains(child) {
                continue;
            }
            let kids = tree(child, items, seen, depth + 1);
            out.push(folder(
                custom_title(item).unwrap_or_else(|| "Folder".into()),
                kids,
                None,
            ));
        } else if is_split(item) {
            if depth + 1 >= 64 || seen.contains(child) {
                continue;
            }
            let panes = tree(child, items, seen, depth + 1);
            if panes.len() >= 2 && panes.iter().all(|p| p.url.is_some()) {
                out.push(folder(
                    custom_title(item).unwrap_or_default(),
                    panes,
                    Some(SPLIT_ROLE),
                ));
            } else {
                out.extend(panes);
            }
        }
    }
    out
}

fn flat_tabs<'a>(
    id: &'a str,
    items: &Items<'a>,
    seen: &mut HashSet<&'a str>,
    pinned: bool,
    splits: bool,
    depth: usize,
) -> Vec<ImportedTab> {
    if depth >= 64 || items.get(id).is_none() || !seen.insert(id) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for child in items.listed(id) {
        let Some(item) = items.get(child) else {
            continue;
        };
        if let Some(t) = tab(item, pinned) {
            if seen.insert(child) {
                out.push(t);
            }
        } else {
            let mut inner = flat_tabs(child, items, seen, pinned, splits, depth + 1);
            if splits
                && is_split(item)
                && inner.len() >= 2
                && inner.iter().all(|t| t.split_id.is_none())
            {
                for t in &mut inner {
                    t.split_id = Some(child.to_owned());
                }
            }
            out.extend(inner);
        }
    }
    out
}

fn emoji(icon: Option<&Value>) -> Option<String> {
    let icon = icon?;
    for key in ["emoji_v2", "emoji"] {
        if let Some(e) = icon
            .get(key)
            .and_then(Value::as_str)
            .filter(|e| !e.is_empty())
        {
            return Some(e.to_owned());
        }
    }
    icon.get("emoji")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .and_then(char::from_u32)
        .map(String::from)
}

fn color(value: &Value) -> Option<String> {
    let c = value.as_object()?;
    let channel = |k: &str| c.get(k).and_then(Value::as_f64);
    Some(hex(channel("red")?, channel("green")?, channel("blue")?))
}

fn first_color(value: &Value, depth: usize) -> Option<String> {
    if depth >= 12 {
        return None;
    }
    if let Some(c) = color(value) {
        return Some(c);
    }
    match value {
        Value::Object(d) => {
            let mut keys: Vec<&String> = d.keys().collect();
            keys.sort();
            keys.into_iter().find_map(|k| first_color(&d[k], depth + 1))
        }
        Value::Array(a) => a.iter().find_map(|v| first_color(v, depth + 1)),
        _ => None,
    }
}

fn mid_tone(theme: Option<&Value>) -> Option<String> {
    let theme = theme?;
    theme
        .get("primaryColorPalette")
        .and_then(|p| p.get("midTone"))
        .and_then(color)
        .or_else(|| first_color(theme, 0))
}

pub fn parse(data: &[u8]) -> Result<ArcSidebar, String> {
    let not_arc = || format!("{SIDEBAR_FILE} is not an Arc sidebar");
    let top: Value = serde_json::from_slice(data).map_err(|_| not_arc())?;
    let containers = top
        .get("sidebar")
        .and_then(|s| s.get("containers"))
        .and_then(Value::as_array)
        .ok_or_else(not_arc)?;
    let Some(main) = main_container(containers) else {
        return Ok(ArcSidebar::default());
    };
    let list = objects(main.get("items"));
    let items = Items::new(&list);
    let mut out = ArcSidebar::default();
    for item in &list {
        if let (Some(id), Some(t)) = (item.get("id").and_then(Value::as_str), tab(item, false)) {
            out.icon_items.entry(t.url).or_insert_with(|| id.to_owned());
        }
    }
    let mut untitled = 0;
    for space in objects(main.get("spaces")) {
        let Some(id) = space.get("id").and_then(Value::as_str) else {
            continue;
        };
        let profile = space
            .get("profile")
            .and_then(profile_directory)
            .unwrap_or_else(|| "Default".into());
        let roots = container_ids(space);
        let mut seen = HashSet::new();
        let pinned: Vec<PinNode> = roots
            .get("pinned")
            .into_iter()
            .flatten()
            .flat_map(|root| tree(root, &items, &mut seen, 0))
            .collect();
        let today: Vec<ImportedTab> = roots
            .get("unpinned")
            .into_iter()
            .flatten()
            .flat_map(|root| flat_tabs(root, &items, &mut seen, false, true, 0))
            .collect();
        let info = space.get("customInfo");
        let name = match space
            .get("title")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        {
            Some(title) => title.to_owned(),
            None => {
                untitled += 1;
                format!("Space {untitled}")
            }
        };
        let icon = info.and_then(|i| i.get("iconType"));
        let theme = super::arc_extras::bounded_theme(info.and_then(|i| i.get("windowTheme")));
        let theme_value: Option<Value> =
            theme.as_deref().and_then(|t| serde_json::from_str(t).ok());
        out.spaces.push(SpaceSuggestion {
            id: id.to_owned(),
            name,
            color: mid_tone(theme_value.as_ref()),
            theme,
            emoji: emoji(icon),
            icon: icon
                .and_then(|i| i.get("icon"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            profile_id: profile,
            pinned,
            tabs: today,
            ..SpaceSuggestion::default()
        });
    }
    for (descriptor, container) in pairs(main.get("topAppsContainerIDs")) {
        let (Some(profile), Some(container)) = (profile_directory(descriptor), container.as_str())
        else {
            continue;
        };
        let mut seen = HashSet::new();
        let tabs = flat_tabs(container, &items, &mut seen, true, false, 0);
        if !tabs.is_empty() {
            out.favorites.entry(profile).or_default().extend(tabs);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    fn sidebar() -> ArcSidebar {
        parse(&std::fs::read(fixture("arc-sidebar/StorableSidebar.json")).unwrap()).unwrap()
    }

    fn space(name: &str) -> SpaceSuggestion {
        sidebar()
            .spaces
            .into_iter()
            .find(|s| s.name == name)
            .unwrap()
    }

    #[test]
    fn top_level_pinned_tabs_and_folders_keep_their_place() {
        let home = space("Home");
        assert_eq!(
            home.pinned
                .iter()
                .map(PinNode::is_folder)
                .collect::<Vec<_>>(),
            vec![false, true, true, false, false]
        );
        assert_eq!(
            home.pinned
                .iter()
                .map(|p| p.title.as_str())
                .collect::<Vec<_>>(),
            vec![
                "Mail",
                "Docs pair",
                "Projects",
                "Cal",
                "Pinned, missing from childrenIds"
            ]
        );
        assert_eq!(home.pinned[3].page_title.as_deref(), Some("Calendar"));
        assert_eq!(home.pinned_count(), 8);
    }

    #[test]
    fn pinned_split_views_come_over_as_splits_with_every_pane() {
        let home = space("Home");
        assert_eq!(home.pinned[1].role.as_deref(), Some(SPLIT_ROLE));
        let projects = &home.pinned[2];
        assert!(projects.role.is_none());
        let inner = projects.children.last().unwrap();
        assert_eq!(inner.role.as_deref(), Some(SPLIT_ROLE));
        assert_eq!(
            inner
                .children
                .iter()
                .map(|c| c.url.clone().unwrap())
                .collect::<Vec<_>>(),
            vec!["https://spec.example/", "https://figma.example/"]
        );
    }

    #[test]
    fn unpinned_split_views_mark_their_tabs() {
        let home = space("Home");
        assert_eq!(
            home.tabs.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(),
            vec![
                "https://news.example/",
                "https://one.example/",
                "https://two.example/",
                "https://three.example/"
            ]
        );
        assert_eq!(
            home.tabs
                .iter()
                .map(|t| t.split_id.as_deref())
                .collect::<Vec<_>>(),
            vec![None, Some("H-USV"), Some("H-USV"), Some("H-USV")]
        );
        assert!(home.tabs.iter().all(|t| !t.pinned));
    }

    #[test]
    fn every_space_and_favorite_is_read() {
        let all = sidebar();
        assert_eq!(
            all.spaces
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Home", "Work"]
        );
        let work = space("Work");
        assert_eq!(work.pinned[1].children.len(), 4);
        let favorites = &all.favorites["Default"];
        assert_eq!(
            favorites.iter().map(|t| t.url.as_str()).collect::<Vec<_>>(),
            vec![
                "https://music.example/",
                "https://chat.example/",
                "https://video.example/"
            ]
        );
        assert!(favorites.iter().all(|t| t.split_id.is_none() && t.pinned));
    }

    #[test]
    fn malformed_cyclic_and_deep_sidebars_never_panic_or_duplicate_folders() {
        let mut items: Vec<Value> = vec![
            serde_json::json!("PIN"),
            serde_json::json!({
                "id": "PIN",
                "childrenIds": ["F1", "F1", "F1", "T1", "T1", "D0", "MISSING"]
            }),
            serde_json::json!("F1"),
            serde_json::json!({
                "id": "F1",
                "parentID": "PIN",
                "title": "Loop A",
                "childrenIds": ["F1", "F2", "T1"],
                "data": { "list": {} }
            }),
            serde_json::json!("F2"),
            serde_json::json!({
                "id": "F2",
                "parentID": "F1",
                "title": "Loop B",
                "childrenIds": ["F1", "F2"],
                "data": { "list": {} }
            }),
            serde_json::json!("T1"),
            serde_json::json!({
                "id": "T1",
                "parentID": "F1",
                "data": {
                    "tab": {
                        "savedURL": "https://loop.example/",
                        "savedTitle": "Loop Tab",
                        "timeLastActiveAt": 1e308
                    }
                }
            }),
        ];
        for depth in 0..75usize {
            let id = format!("D{depth}");
            let child = if depth + 1 < 75 {
                vec![format!("D{}", depth + 1)]
            } else {
                vec!["DEEP-TAB".to_owned()]
            };
            items.push(serde_json::json!(id));
            items.push(serde_json::json!({
                "id": id,
                "parentID": if depth == 0 { "PIN".to_owned() } else { format!("D{}", depth - 1) },
                "title": format!("Level {depth}"),
                "childrenIds": child,
                "data": { "list": {} }
            }));
        }
        items.push(serde_json::json!("DEEP-TAB"));
        items.push(serde_json::json!({
            "id": "DEEP-TAB",
            "parentID": "D74",
            "data": { "tab": { "savedURL": "https://deep.example/", "savedTitle": "Deep" } }
        }));
        let doc = serde_json::json!({
            "sidebar": {
                "containers": [
                    { "global": {} },
                    {
                        "items": items,
                        "spaces": [
                            {
                                "id": "S-LOOP",
                                "title": "Cyclic",
                                "profile": { "default": true },
                                "containerIDs": ["pinned", "PIN"],
                                "customInfo": {
                                    "iconType": { "emoji": 0x1_0000_0041u64 }
                                }
                            }
                        ]
                    }
                ]
            }
        });
        let parsed = parse(&serde_json::to_vec(&doc).unwrap()).unwrap();
        assert_eq!(parsed.spaces.len(), 1);
        let space = &parsed.spaces[0];
        assert_eq!(space.emoji, None);
        let loop_folders: Vec<&PinNode> = space
            .pinned
            .iter()
            .filter(|n| n.title == "Loop A")
            .collect();
        assert_eq!(loop_folders.len(), 1);
        assert_eq!(loop_folders[0].children.len(), 2);
        assert!(loop_folders[0].children[0].children.is_empty());
        assert_eq!(space.tabs.len(), 0);
        assert!(
            parse(b"{}").is_err()
                && parse(b"{").is_err()
                && parse(br#"{"sidebar":{"containers":[]}}"#)
                    .unwrap()
                    .spaces
                    .is_empty()
        );
        let tab_item = doc["sidebar"]["containers"][1]["items"][7]
            .as_object()
            .unwrap();
        assert_eq!(tab(tab_item, true).unwrap().last_active, None);

        let mut shared_items = Vec::new();
        for depth in 0..63usize {
            let id = format!("C{depth}");
            let kids = if depth == 0 {
                vec!["C1".to_owned(), "SHALLOW".to_owned()]
            } else if depth + 1 < 63 {
                vec![format!("C{}", depth + 1)]
            } else {
                vec!["P1".to_owned(), "P2".to_owned()]
            };
            shared_items.push(serde_json::json!(id));
            shared_items.push(serde_json::json!({
                "id": id,
                "title": id,
                "childrenIds": kids,
                "data": { "list": {} }
            }));
        }
        for (id, kids) in [
            ("P1", vec!["LEAF"]),
            ("P2", vec!["LEAF"]),
            ("SHALLOW", vec!["LEAF"]),
            ("LEAF", vec!["LEAF-TAB"]),
        ] {
            shared_items.push(serde_json::json!(id));
            shared_items.push(serde_json::json!({
                "id": id,
                "title": id,
                "childrenIds": kids,
                "data": { "list": {} }
            }));
        }
        shared_items.push(serde_json::json!("LEAF-TAB"));
        shared_items.push(serde_json::json!({
            "id": "LEAF-TAB",
            "data": { "tab": { "savedURL": "https://leaf.example/", "savedTitle": "Leaf" } }
        }));
        let shared_doc = serde_json::json!({
            "sidebar": {
                "containers": [
                    { "global": {} },
                    {
                        "items": shared_items,
                        "spaces": [{
                            "id": "S-DEPTH",
                            "title": "Depth",
                            "profile": { "default": true },
                            "containerIDs": ["pinned", "C0"]
                        }]
                    }
                ]
            }
        });
        let shared_parsed = parse(&serde_json::to_vec(&shared_doc).unwrap()).unwrap();
        let top = &shared_parsed.spaces[0].pinned;
        let mut cursor = top;
        for _ in 0..62 {
            cursor = &cursor[0].children;
        }
        assert_eq!(cursor.len(), 2);
        assert_eq!(cursor[0].children.len(), 0);
        assert_eq!(cursor[1].children.len(), 0);
        assert_eq!(top[1].title, "SHALLOW");
        assert_eq!(top[1].children.len(), 1);
        assert_eq!(top[1].children[0].children.len(), 1);
        assert_eq!(
            top[1].children[0].children[0].url.as_deref(),
            Some("https://leaf.example/")
        );
    }

    #[test]
    fn large_multi_space_sidebar_parses_cleanly() {
        let mut items = Vec::new();
        let mut spaces = Vec::new();
        for s in 0..12usize {
            let pin_id = format!("PIN-{s}");
            let unpin_id = format!("UNPIN-{s}");
            let mut pin_kids = Vec::new();
            let mut unpin_kids = Vec::new();
            for i in 0..80usize {
                let tid = format!("PT-{s}-{i}");
                pin_kids.push(tid.clone());
                items.push(serde_json::json!(tid));
                items.push(serde_json::json!({
                    "id": tid,
                    "parentID": pin_id,
                    "data": { "tab": { "savedURL": format!("https://pin-{s}-{i}.example/"), "savedTitle": format!("Pin {i}") } }
                }));
                let uid = format!("UT-{s}-{i}");
                unpin_kids.push(uid.clone());
                items.push(serde_json::json!(uid));
                items.push(serde_json::json!({
                    "id": uid,
                    "parentID": unpin_id,
                    "data": { "tab": { "savedURL": format!("https://open-{s}-{i}.example/"), "savedTitle": format!("Open {i}") } }
                }));
            }
            items.push(serde_json::json!(pin_id));
            items.push(serde_json::json!({ "id": pin_id, "childrenIds": pin_kids }));
            items.push(serde_json::json!(unpin_id));
            items.push(serde_json::json!({ "id": unpin_id, "childrenIds": unpin_kids }));
            let profile = if s < 4 {
                serde_json::json!({ "default": true })
            } else {
                serde_json::json!({ "custom": { "_0": { "directoryBasename": format!("Profile {}", s / 4) } } })
            };
            spaces.push(serde_json::json!({
                "id": format!("SPACE-{s}"),
                "title": format!("Space {s}"),
                "profile": profile,
                "containerIDs": ["pinned", pin_id, "unpinned", unpin_id],
            }));
        }
        let doc = serde_json::json!({
            "sidebar": { "containers": [ { "global": {} }, { "items": items, "spaces": spaces } ] }
        });
        let parsed = parse(&serde_json::to_vec(&doc).unwrap()).unwrap();
        assert_eq!(parsed.spaces.len(), 12);
        assert!(
            parsed
                .spaces
                .iter()
                .all(|s| s.pinned.len() == 80 && s.tabs.len() == 80)
        );
    }
}
