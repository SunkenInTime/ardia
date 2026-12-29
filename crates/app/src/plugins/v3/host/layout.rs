use std::collections::HashMap;

use serde_json::{Map, Value, json};
use state::groups::GroupColor;
use state::model::Orientation;
use state::saved_layout::{
    LayoutFolder, LayoutGroup, LayoutPin, LayoutSlot, LayoutSplit, LayoutTab, MAX_LAYOUT_GROUPS,
    MAX_LAYOUT_TABS, SavedLayout,
};
use state::{ContainerId, GroupId, ProfileId, TabId};

use super::browser::MAX_URL_BYTES;

pub const MAX_LAYOUT_ID_BYTES: usize = 256;
pub const MAX_LAYOUT_TITLE_BYTES: usize = 2048;
pub const MAX_LAYOUT_NAME_BYTES: usize = 256;
pub const MAX_LAYOUT_ICON_BYTES: usize = 64 * 1024;

const COLOR: &str = "\"grey\" | \"blue\" | \"red\" | \"yellow\" | \"green\" | \"pink\" | \"purple\" | \"cyan\" | \"orange\" | \"none\"";
const ORIENTATION: &str = "\"horizontal\" | \"vertical\"";

pub fn layout_type() -> String {
    format!(
        "{{ windowId: string; profile: string; tabs: Array<{{ id: string; url: string; title: string; customTitle: string | null; container: string | null; favicon: string | null; pinKind: \"tile\" | \"row\" | null; homeUrl: string | null; pinKey: string | null; profile: string; active: boolean; muted: boolean; groupId: string | null; folderId: string | null }}>; groups: Array<{{ id: string; title: string; color: {COLOR} | null; icon: string | null; collapsed: boolean; pinned: boolean; parentId: string | null }}>; folders: Array<{{ id: string; name: string }}>; splits: Array<{{ id: string; orientation: {ORIENTATION}; slots: Array<{{ tabId: string; size: number }} | {{ stack: [string, string]; size: number; stackSizes: [number, number] }}> }}> }}"
    )
}

pub fn restore_type() -> String {
    format!(
        "{{ windowId?: string; profile?: string; closeOthers?: boolean; tabs: Array<{{ id?: string; url: string; title?: string; customTitle?: string | null; container?: string | null; favicon?: string | null; pin?: \"tile\" | \"row\" | boolean; pinKind?: \"tile\" | \"row\" | null; homeUrl?: string | null; pinKey?: string | null; profile?: string; active?: boolean; muted?: boolean; groupId?: string | null; folderId?: string | null }}>; groups?: Array<{{ id: string; title?: string; color?: {COLOR} | null; icon?: string | null; collapsed?: boolean; pinned?: boolean; parentId?: string | null }}>; folders?: Array<{{ id: string; name?: string }}>; splits?: Array<{{ id?: string; orientation?: {ORIENTATION}; slots: Array<{{ tabId: string; size?: number }} | {{ stack: [string, string]; size?: number; stackSizes?: [number, number] }}> }}> }}"
    )
}

fn orientation_key(orientation: Orientation) -> &'static str {
    match orientation {
        Orientation::Horizontal => "horizontal",
        Orientation::Vertical => "vertical",
    }
}

pub fn layout_json(layout: &SavedLayout) -> Value {
    let tab_id = |i: usize| {
        layout.tabs[i]
            .id
            .as_ref()
            .map_or_else(String::new, TabId::to_string)
    };
    let group_id = |i: usize| {
        layout.groups[i]
            .id
            .as_ref()
            .map_or_else(String::new, ToString::to_string)
    };
    let folder_id = |i: usize| layout.folders[i].id.clone().unwrap_or_default();
    json!({
        "windowId": layout.window.as_ref().map(ToString::to_string),
        "profile": layout.profile.as_ref().map(ToString::to_string),
        "tabs": layout.tabs.iter().enumerate().map(|(i, t)| json!({
            "id": tab_id(i),
            "url": t.url,
            "title": t.title,
            "customTitle": t.custom_title,
            "container": t.container.as_ref().map(ToString::to_string),
            "favicon": t.favicon,
            "pinKind": t.pin.map(|pin| match pin {
                LayoutPin::Tile => "tile",
                LayoutPin::Row => "row",
            }),
            "homeUrl": t.pinned_url,
            "pinKey": t.pin_key,
            "profile": t.profile.as_ref().map(ToString::to_string),
            "active": layout.active == Some(i),
            "muted": t.muted,
            "groupId": t.group.map(group_id),
            "folderId": t.folder.map(folder_id),
        })).collect::<Vec<_>>(),
        "groups": layout.groups.iter().enumerate().map(|(i, g)| json!({
            "id": group_id(i),
            "title": g.name,
            "color": g.color.map(GroupColor::key),
            "icon": g.icon,
            "collapsed": g.collapsed,
            "pinned": g.pinned,
            "parentId": g.parent.map(group_id),
        })).collect::<Vec<_>>(),
        "folders": layout.folders.iter().enumerate().map(|(i, f)| json!({
            "id": folder_id(i),
            "name": f.name,
        })).collect::<Vec<_>>(),
        "splits": layout.splits.iter().map(|s| json!({
            "id": s.id.as_ref().map(ToString::to_string),
            "orientation": orientation_key(s.orientation),
            "slots": s.slots.iter().map(|slot| match slot {
                LayoutSlot::Pane { size, tab } => json!({ "tabId": tab_id(*tab), "size": size }),
                LayoutSlot::Stack { size, stack, stack_sizes } => json!({
                    "stack": [tab_id(stack[0]), tab_id(stack[1])],
                    "size": size,
                    "stackSizes": stack_sizes,
                }),
            }).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

pub fn fits_a_restore(layout: &SavedLayout) -> Result<(), String> {
    if layout.tabs.len() > MAX_LAYOUT_TABS {
        return Err(format!(
            "this window holds {} tabs, and a layout holds at most {MAX_LAYOUT_TABS}",
            layout.tabs.len()
        ));
    }
    if layout.groups.len() > MAX_LAYOUT_GROUPS {
        return Err(format!(
            "this window holds {} groups, and a layout holds at most {MAX_LAYOUT_GROUPS}",
            layout.groups.len()
        ));
    }
    for (i, tab) in layout.tabs.iter().enumerate() {
        if tab.url.len() > MAX_URL_BYTES {
            return Err(format!("tabs[{i}].url is longer than restoreLayout takes"));
        }
        if tab
            .pinned_url
            .as_ref()
            .is_some_and(|home| home.len() > MAX_URL_BYTES)
        {
            return Err(format!(
                "tabs[{i}].homeUrl is longer than restoreLayout takes"
            ));
        }
        if tab
            .custom_title
            .as_ref()
            .is_some_and(|title| title.len() > MAX_LAYOUT_TITLE_BYTES)
        {
            return Err(format!(
                "tabs[{i}].customTitle is longer than restoreLayout takes"
            ));
        }
    }
    Ok(())
}

fn clip(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

fn safe_favicon(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let lower = raw.get(..11).unwrap_or(raw).to_ascii_lowercase();
    let remote = (lower.starts_with("https://") || lower.starts_with("http://"))
        && raw.len() <= MAX_URL_BYTES;
    let image = lower.starts_with("data:image/") && raw.len() <= MAX_LAYOUT_ICON_BYTES;
    (!raw.chars().any(char::is_control) && (remote || image)).then(|| raw.to_owned())
}

fn text<'a>(fields: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    fields
        .get(name)
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
}

fn flag(fields: &Map<String, Value>, name: &str) -> bool {
    fields.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn size(value: Option<&Value>) -> f64 {
    value
        .and_then(Value::as_f64)
        .filter(|s| s.is_finite() && *s > 0.0)
        .unwrap_or(0.0)
}

fn objects<'a>(
    options: &'a Map<String, Value>,
    name: &str,
    most: usize,
) -> Result<Vec<&'a Map<String, Value>>, String> {
    let Some(value) = options.get(name).filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let list = value
        .as_array()
        .ok_or_else(|| format!("{name} must be an array"))?;
    if list.len() > most {
        return Err(format!("{name} holds at most {most} entries"));
    }
    list.iter()
        .enumerate()
        .map(|(i, v)| {
            v.as_object()
                .ok_or_else(|| format!("{name}[{i}] must be an object"))
        })
        .collect()
}

fn ids(
    entries: &[&Map<String, Value>],
    what: &str,
    required: bool,
) -> Result<HashMap<String, usize>, String> {
    let mut out = HashMap::new();
    for (i, fields) in entries.iter().enumerate() {
        let Some(id) = text(fields, "id") else {
            if required {
                return Err(format!("{what}[{i}].id must be a string"));
            }
            continue;
        };
        if id.len() > MAX_LAYOUT_ID_BYTES {
            return Err(format!(
                "{what}[{i}].id must be at most {MAX_LAYOUT_ID_BYTES} bytes"
            ));
        }
        if out.insert(id.to_owned(), i).is_some() {
            return Err(format!("{what}[{i}].id repeats an earlier id"));
        }
    }
    Ok(out)
}

fn reference(
    fields: &Map<String, Value>,
    name: &str,
    known: &HashMap<String, usize>,
    at: &str,
) -> Result<Option<usize>, String> {
    match fields.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) if id.is_empty() => Ok(None),
        Some(Value::String(id)) => known
            .get(id.as_str())
            .copied()
            .map(Some)
            .ok_or_else(|| format!("{at}.{name} names nothing in the layout")),
        Some(_) => Err(format!("{at}.{name} must be a string or null")),
    }
}

fn pin_of(fields: &Map<String, Value>) -> Option<LayoutPin> {
    match fields.get("pin").or_else(|| fields.get("pinKind")) {
        Some(Value::String(kind)) if kind.eq_ignore_ascii_case("tile") => Some(LayoutPin::Tile),
        Some(Value::String(kind)) if kind.eq_ignore_ascii_case("row") => Some(LayoutPin::Row),
        Some(Value::Bool(true)) => Some(LayoutPin::Row),
        _ => None,
    }
}

pub struct Restore {
    pub layout: SavedLayout,
    pub close_others: bool,
}

pub fn parse_restore(
    options: &Map<String, Value>,
    open_url: impl Fn(&str) -> Result<String, String>,
    checked_profile: impl Fn(Option<&str>) -> Result<Option<ProfileId>, String>,
) -> Result<Restore, String> {
    let tabs = match options.get("tabs") {
        Some(Value::Array(_)) => objects(options, "tabs", MAX_LAYOUT_TABS)?,
        _ => return Err("tabs must be an array".into()),
    };
    let groups = objects(options, "groups", MAX_LAYOUT_GROUPS)?;
    let folders = objects(options, "folders", tabs.len())?;
    let splits = objects(options, "splits", tabs.len())?;
    let tab_ids = ids(&tabs, "tabs", false)?;
    let group_ids = ids(&groups, "groups", true)?;
    let folder_ids = ids(&folders, "folders", true)?;
    let mut active = None;
    let mut layout_tabs = Vec::with_capacity(tabs.len());
    for (i, fields) in tabs.iter().enumerate() {
        let at = format!("tabs[{i}]");
        let url = match fields.get("url") {
            Some(Value::String(url)) if url.is_empty() => String::new(),
            Some(Value::String(url)) => open_url(url).map_err(|e| format!("{at}.url: {e}"))?,
            _ => return Err(format!("{at}.url must be a string")),
        };
        let pinned_url = text(fields, "homeUrl")
            .map(|home| open_url(home).map_err(|e| format!("{at}.homeUrl: {e}")))
            .transpose()?;
        if text(fields, "pinKey").is_some_and(|key| key.len() > MAX_LAYOUT_ID_BYTES) {
            return Err(format!(
                "{at}.pinKey must be at most {MAX_LAYOUT_ID_BYTES} bytes"
            ));
        }
        let pin_key = text(fields, "pinKey")
            .or_else(|| text(fields, "id"))
            .filter(|key| key.len() <= MAX_LAYOUT_ID_BYTES)
            .map(str::to_owned);
        if text(fields, "customTitle").is_some_and(|title| title.len() > MAX_LAYOUT_TITLE_BYTES) {
            return Err(format!(
                "{at}.customTitle must be at most {MAX_LAYOUT_TITLE_BYTES} bytes"
            ));
        }
        if flag(fields, "active") && active.is_none() {
            active = Some(i);
        }
        let container = text(fields, "container")
            .map(|raw| {
                (raw.len() <= MAX_LAYOUT_ID_BYTES)
                    .then(|| ContainerId::new(raw))
                    .ok_or_else(|| {
                        format!("{at}.container must be at most {MAX_LAYOUT_ID_BYTES} bytes")
                    })
            })
            .transpose()?;
        layout_tabs.push(LayoutTab {
            id: None,
            custom_title: text(fields, "customTitle").map(str::to_owned),
            container,
            pin_key,
            url,
            title: clip(
                fields.get("title").and_then(Value::as_str).unwrap_or(""),
                MAX_LAYOUT_TITLE_BYTES,
            ),
            favicon: text(fields, "favicon").and_then(safe_favicon),
            profile: checked_profile(text(fields, "profile")).map_err(|e| format!("{at}: {e}"))?,
            pin: pin_of(fields),
            pinned_url,
            muted: flag(fields, "muted"),
            group: reference(fields, "groupId", &group_ids, &at)?,
            folder: reference(fields, "folderId", &folder_ids, &at)?,
        });
    }
    let layout_groups = groups
        .iter()
        .enumerate()
        .map(|(i, fields)| {
            Ok(LayoutGroup {
                id: text(fields, "id").map(GroupId::new),
                name: clip(text(fields, "title").unwrap_or(""), MAX_LAYOUT_NAME_BYTES),
                icon: text(fields, "icon")
                    .filter(|icon| icon.len() <= MAX_LAYOUT_ICON_BYTES)
                    .map(str::to_owned),
                color: text(fields, "color").and_then(GroupColor::from_key),
                collapsed: flag(fields, "collapsed"),
                pinned: flag(fields, "pinned"),
                parent: reference(fields, "parentId", &group_ids, &format!("groups[{i}]"))?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let layout_folders = folders
        .iter()
        .map(|fields| LayoutFolder {
            id: text(fields, "id").map(str::to_owned),
            name: clip(text(fields, "name").unwrap_or(""), MAX_LAYOUT_NAME_BYTES),
        })
        .collect();
    let tab_at = |id: Option<&Value>, at: &str| -> Result<usize, String> {
        id.and_then(Value::as_str)
            .and_then(|id| tab_ids.get(id).copied())
            .ok_or_else(|| format!("{at} names no tab in the layout"))
    };
    let mut in_split: HashMap<usize, String> = HashMap::new();
    let layout_splits = splits
        .iter()
        .enumerate()
        .map(|(i, fields)| {
            let orientation = match text(fields, "orientation") {
                Some("vertical") => Orientation::Vertical,
                Some("horizontal") | None => Orientation::Horizontal,
                Some(_) => {
                    return Err(format!(
                        "splits[{i}].orientation must be horizontal or vertical"
                    ));
                }
            };
            let slots = objects(fields, "slots", state::splits::MAX_SPLIT_PANES)
                .map_err(|e| format!("splits[{i}].{e}"))?
                .iter()
                .enumerate()
                .map(|(n, slot)| {
                    let at = format!("splits[{i}].slots[{n}]");
                    match slot.get("stack").and_then(Value::as_array) {
                        Some(stack) => {
                            let [a, b] = stack.as_slice() else {
                                return Err(format!("{at}.stack must name two tabs"));
                            };
                            let shares = slot.get("stackSizes").and_then(Value::as_array);
                            let share = |k: usize| size(shares.and_then(|s| s.get(k)));
                            Ok(LayoutSlot::Stack {
                                size: size(slot.get("size")),
                                stack: [
                                    tab_at(Some(a), &format!("{at}.stack[0]"))?,
                                    tab_at(Some(b), &format!("{at}.stack[1]"))?,
                                ],
                                stack_sizes: [share(0), share(1)],
                            })
                        }
                        None => Ok(LayoutSlot::Pane {
                            size: size(slot.get("size")),
                            tab: tab_at(slot.get("tabId"), &format!("{at}.tabId"))?,
                        }),
                    }
                })
                .collect::<Result<Vec<_>, String>>()?;
            let panes: usize = slots.iter().map(|slot| slot.tabs().len()).sum();
            if !(2..=state::splits::MAX_SPLIT_PANES).contains(&panes) {
                return Err(format!("splits[{i}] must hold two or three tabs"));
            }
            for (n, slot) in slots.iter().enumerate() {
                for tab in slot.tabs() {
                    let at = format!("splits[{i}].slots[{n}]");
                    if let Some(earlier) = in_split.insert(tab, at.clone()) {
                        return Err(format!("{at} names a tab that {earlier} already holds"));
                    }
                }
            }
            Ok(LayoutSplit {
                id: None,
                orientation,
                slots,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Restore {
        layout: SavedLayout {
            window: None,
            profile: checked_profile(text(options, "profile"))?,
            tabs: layout_tabs,
            groups: layout_groups,
            folders: layout_folders,
            splits: layout_splits,
            active,
        },
        close_others: flag(options, "closeOthers"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(url: &str) -> Result<String, String> {
        if url.starts_with("https://") {
            Ok(url.to_owned())
        } else {
            Err("plugins can't open local or privileged URLs".into())
        }
    }

    fn any_profile(raw: Option<&str>) -> Result<Option<ProfileId>, String> {
        Ok(raw.map(ProfileId::new))
    }

    fn parse(options: Value) -> Result<Restore, String> {
        parse_restore(options.as_object().expect("an object"), open, any_profile)
    }

    #[test]
    fn ids_link_tabs_to_groups_folders_and_splits() {
        let restore = parse(json!({
            "closeOthers": true,
            "tabs": [
                { "id": "t1", "url": "https://a.example/", "pinKind": "tile", "folderId": "f" },
                { "id": "t2", "url": "https://b.example/", "groupId": "inner", "active": true },
                { "id": "t3", "url": "", "groupId": "outer" },
                { "url": "https://c.example/", "pinKey": "pin-7", "pin": "row" },
            ],
            "groups": [
                { "id": "outer", "title": "Work", "color": "blue" },
                { "id": "inner", "parentId": "outer", "collapsed": true },
            ],
            "folders": [{ "id": "f", "name": "Inbox" }],
            "splits": [{ "orientation": "vertical", "slots": [
                { "tabId": "t2", "size": 0.25 },
                { "stack": ["t3", "t1"], "size": 0.75, "stackSizes": [0.5, 0.5] },
            ] }],
        }))
        .expect("a layout");
        assert!(restore.close_others);
        let layout = restore.layout;
        assert_eq!(layout.active, Some(1));
        assert_eq!(layout.tabs[0].folder, Some(0));
        assert_eq!(layout.tabs[0].pin, Some(LayoutPin::Tile));
        assert_eq!(layout.tabs[0].pin_key.as_deref(), Some("t1"));
        assert_eq!(layout.tabs[1].group, Some(1));
        assert_eq!(layout.tabs[2].url, "", "an empty URL is a blank tab");
        assert_eq!(layout.tabs[3].pin, Some(LayoutPin::Row));
        assert_eq!(layout.tabs[3].pin_key.as_deref(), Some("pin-7"));
        assert_eq!(layout.groups[1].parent, Some(0));
        assert_eq!(layout.groups[0].color, Some(GroupColor::Blue));
        assert_eq!(layout.folders[0].name, "Inbox");
        assert_eq!(layout.folders[0].id.as_deref(), Some("f"));
        assert_eq!(
            layout.groups[1]
                .id
                .as_ref()
                .map(ToString::to_string)
                .as_deref(),
            Some("inner")
        );
        assert_eq!(layout.splits[0].orientation, Orientation::Vertical);
        assert_eq!(
            layout.splits[0].slots[1],
            LayoutSlot::Stack {
                size: 0.75,
                stack: [2, 0],
                stack_sizes: [0.5, 0.5]
            }
        );
    }

    #[test]
    fn a_bad_entry_anywhere_refuses_the_whole_layout_and_says_where() {
        for (options, place) in [
            (json!({}), "tabs must be an array"),
            (json!({ "tabs": [{ "url": 3 }] }), "tabs[0].url"),
            (
                json!({ "tabs": [{ "url": "https://a.example/" }, { "url": "file:///etc/passwd" }] }),
                "tabs[1].url",
            ),
            (
                json!({ "tabs": [{ "url": "https://a.example/", "homeUrl": "chrome://settings" }] }),
                "tabs[0].homeUrl",
            ),
            (
                json!({ "tabs": [{ "url": "https://a.example/", "groupId": "gone" }] }),
                "tabs[0].groupId",
            ),
            (
                json!({ "tabs": [{ "id": "x", "url": "https://a.example/" }, { "id": "x", "url": "https://b.example/" }] }),
                "tabs[1].id",
            ),
            (
                json!({ "tabs": [{ "url": "https://a.example/" }], "groups": [{ "title": "no id" }] }),
                "groups[0].id",
            ),
            (
                json!({ "tabs": [{ "url": "https://a.example/" }], "groups": [{ "id": "g", "parentId": "gone" }] }),
                "groups[0].parentId",
            ),
            (
                json!({ "tabs": [{ "id": "a", "url": "https://a.example/" }], "splits": [{ "slots": [{ "tabId": "a" }, { "tabId": "gone" }] }] }),
                "splits[0].slots[1].tabId",
            ),
            (
                json!({ "tabs": [{ "id": "a", "url": "https://a.example/" }], "splits": [{ "orientation": "diagonal", "slots": [] }] }),
                "splits[0].orientation",
            ),
            (
                json!({ "tabs": [{ "id": "a", "url": "https://a.example/" }], "splits": [{ "slots": [{ "stack": ["a"] }] }] }),
                "splits[0].slots[0].stack",
            ),
            (
                json!({ "tabs": vec![json!({ "url": "https://a.example/" }); MAX_LAYOUT_TABS + 1] }),
                "tabs holds at most",
            ),
            (
                json!({ "tabs": [{ "url": "https://a.example/" }], "groups": [{ "id": "g", "parentId": 7 }] }),
                "groups[0].parentId must be a string or null",
            ),
            (
                json!({ "tabs": [{ "url": "https://a.example/", "folderId": 3 }] }),
                "tabs[0].folderId must be a string or null",
            ),
            (
                json!({ "tabs": [{ "id": "a", "url": "https://a.example/", "pinKey": "k".repeat(MAX_LAYOUT_ID_BYTES + 1) }] }),
                "tabs[0].pinKey must be at most",
            ),
            (
                json!({ "tabs": [{ "url": "https://a.example/", "customTitle": "t".repeat(MAX_LAYOUT_TITLE_BYTES + 1) }] }),
                "tabs[0].customTitle must be at most",
            ),
            (
                json!({ "tabs": [
                    { "id": "a", "url": "https://a.example/" },
                    { "id": "b", "url": "https://b.example/" },
                    { "id": "c", "url": "https://c.example/" },
                ], "splits": [
                    { "slots": [{ "tabId": "a" }, { "tabId": "b" }] },
                    { "slots": [{ "tabId": "b" }, { "tabId": "c" }] },
                ] }),
                "splits[1].slots[0] names a tab that splits[0].slots[1] already holds",
            ),
            (
                json!({ "tabs": [
                    { "id": "a", "url": "https://a.example/" },
                    { "id": "b", "url": "https://b.example/" },
                    { "id": "c", "url": "https://c.example/" },
                ], "splits": [
                    { "slots": [{ "tabId": "a" }, { "tabId": "b" }] },
                    { "slots": [{ "tabId": "c" }] },
                ] }),
                "splits[1] must hold two or three tabs",
            ),
        ] {
            let error = parse(options.clone()).err().unwrap_or_default();
            assert!(error.contains(place), "{options}: {error}");
        }
    }

    #[test]
    fn titles_are_clipped_and_only_web_or_image_favicons_are_kept() {
        let long = "é".repeat(MAX_LAYOUT_TITLE_BYTES);
        let layout = parse(json!({ "tabs": [
            { "url": "https://a.example/", "title": long, "favicon": "https://a.example/icon.png" },
            { "url": "https://a.example/", "favicon": "data:image/png;base64,AAAA" },
            { "url": "https://a.example/", "favicon": "file:///etc/passwd" },
            { "url": "https://a.example/", "favicon": "javascript:alert(1)" },
            { "url": "https://a.example/", "favicon": format!("data:image/png;base64,{}", "A".repeat(MAX_LAYOUT_ICON_BYTES)) },
            { "url": "https://a.example/", "favicon": "https://a.example/\nicon" },
        ] }))
        .expect("a layout")
        .layout;
        assert!(layout.tabs[0].title.len() <= MAX_LAYOUT_TITLE_BYTES);
        assert!(layout.tabs[0].title.chars().all(|c| c == 'é'));
        assert_eq!(
            layout
                .tabs
                .iter()
                .map(|t| t.favicon.is_some())
                .collect::<Vec<_>>(),
            [true, true, false, false, false, false]
        );
    }

    #[test]
    fn what_layout_reads_is_what_restore_layout_takes() {
        let read = layout_type();
        let restore = restore_type();
        for color in GroupColor::ALL {
            let key = format!("\"{}\"", color.key());
            assert!(read.contains(&key) && restore.contains(&key), "{key}");
        }
        for field in [
            "pinKey",
            "homeUrl",
            "groupId",
            "folderId",
            "parentId",
            "stackSizes",
            "orientation",
            "collapsed",
            "favicon",
        ] {
            assert!(read.contains(field) && restore.contains(field), "{field}");
        }
        let layout = SavedLayout {
            window: Some("w1".into()),
            profile: Some(ProfileId::new("default")),
            tabs: vec![
                LayoutTab {
                    id: Some(TabId::new("t1")),
                    url: "https://a.example/".into(),
                    group: Some(0),
                    ..LayoutTab::default()
                },
                LayoutTab {
                    id: Some(TabId::new("t2")),
                    url: "https://b.example/".into(),
                    ..LayoutTab::default()
                },
            ],
            groups: vec![LayoutGroup {
                id: Some("g1".into()),
                name: "Work".into(),
                color: Some(GroupColor::Green),
                ..LayoutGroup::default()
            }],
            splits: vec![LayoutSplit {
                id: None,
                orientation: Orientation::Horizontal,
                slots: vec![
                    LayoutSlot::Pane { size: 0.5, tab: 0 },
                    LayoutSlot::Pane { size: 0.5, tab: 1 },
                ],
            }],
            active: Some(1),
            ..SavedLayout::default()
        };
        let back = parse(layout_json(&layout)).expect("the read parses").layout;
        assert_eq!(back.tabs[0].group, Some(0));
        assert_eq!(back.groups[0].name, "Work");
        assert_eq!(back.groups[0].color, Some(GroupColor::Green));
        assert_eq!(back.splits[0].slots, layout.splits[0].slots);
        assert_eq!(back.active, Some(1));
    }

    #[test]
    fn a_window_too_big_to_restore_is_refused_when_it_is_read() {
        let tabs = |n: usize| SavedLayout {
            tabs: vec![LayoutTab::default(); n],
            ..SavedLayout::default()
        };
        assert!(fits_a_restore(&tabs(MAX_LAYOUT_TABS)).is_ok());
        assert!(
            fits_a_restore(&tabs(MAX_LAYOUT_TABS + 1))
                .err()
                .is_some_and(|e| e.contains("at most 500"))
        );
        let groups = SavedLayout {
            groups: vec![LayoutGroup::default(); MAX_LAYOUT_GROUPS + 1],
            ..tabs(1)
        };
        assert!(fits_a_restore(&groups).is_err());
        let long_url = SavedLayout {
            tabs: vec![LayoutTab {
                url: format!("https://a.example/{}", "x".repeat(MAX_URL_BYTES)),
                ..LayoutTab::default()
            }],
            ..SavedLayout::default()
        };
        assert!(
            fits_a_restore(&long_url)
                .err()
                .is_some_and(|e| e.contains("tabs[0].url"))
        );
        let long_title = SavedLayout {
            tabs: vec![LayoutTab {
                custom_title: Some("t".repeat(MAX_LAYOUT_TITLE_BYTES + 1)),
                ..LayoutTab::default()
            }],
            ..SavedLayout::default()
        };
        assert!(
            fits_a_restore(&long_title)
                .err()
                .is_some_and(|e| e.contains("tabs[0].customTitle"))
        );
    }

    #[test]
    fn custom_titles_and_containers_round_trip() {
        let layout = SavedLayout {
            tabs: vec![LayoutTab {
                id: Some(TabId::new("t1")),
                url: "https://a.example/".into(),
                custom_title: Some("Quarterly".into()),
                container: Some(ContainerId::new("ctr-work")),
                ..LayoutTab::default()
            }],
            ..SavedLayout::default()
        };
        let back = parse(layout_json(&layout)).expect("the read parses").layout;
        assert_eq!(back.tabs[0].custom_title.as_deref(), Some("Quarterly"));
        assert_eq!(back.tabs[0].container, Some(ContainerId::new("ctr-work")));
    }
}
