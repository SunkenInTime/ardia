use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::firefox::{decompress_mozlz4, session_file, session_problem};
use super::sqlite::Snapshot;
use super::{ImportedTab, PinNode, SpaceSuggestion, hex};

#[derive(Clone, Debug, PartialEq)]
pub struct ZenSidebar {
    pub spaces: Vec<SpaceSuggestion>,
    pub essentials: Vec<ImportedTab>,
    pub separate_essentials: bool,
    pub favicons: Vec<super::favicons::ImportedFavicon>,
    pub newer_session_failure: Option<String>,
}

impl Default for ZenSidebar {
    fn default() -> Self {
        ZenSidebar {
            spaces: Vec::new(),
            essentials: Vec::new(),
            separate_essentials: true,
            favicons: Vec::new(),
            newer_session_failure: None,
        }
    }
}

pub fn session_files(profile: &Path) -> Vec<PathBuf> {
    let backups = profile.join("zen-sessions-backup");
    let mut dated: Vec<String> = std::fs::read_dir(&backups)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("zen-sessions-") && n.ends_with(".jsonlz4"))
        .collect();
    dated.sort_by(|a, b| b.cmp(a));
    let mut files = vec![
        profile.join("zen-sessions.jsonlz4"),
        backups.join("clean.jsonlz4"),
        backups.join("recovery.baklz4"),
    ];
    files.extend(dated.iter().map(|n| backups.join(n)));
    files.extend(session_file(profile));
    files
        .into_iter()
        .filter(|f| !super::confirmed_absent(f))
        .collect()
}

pub const NO_SESSION: &str = "No Zen session in this profile";

pub fn load(profile: &Path, profile_id: &str) -> Result<ZenSidebar, String> {
    let files = session_files(profile);
    if files.is_empty() {
        return Err(session_problem(profile).unwrap_or_else(|| NO_SESSION.into()));
    }
    let separate = separate_essentials(profile);
    let mut failure = None;
    let mut parsed = false;
    let mut stored: Vec<Value> = Vec::new();
    for pass in 0..2 {
        for file in &files {
            let read = crate::read_regular(file, crate::PROFILE_FILE_BYTES)
                .map_err(|e| e.to_string())
                .and_then(|data| decompress_mozlz4(&data))
                .and_then(|json| parse(&json, profile_id, &stored));
            match read {
                Ok(mut sidebar) => {
                    parsed = true;
                    sidebar.separate_essentials = separate;
                    if !sidebar.spaces.is_empty() {
                        sidebar.newer_session_failure = failure;
                        return Ok(sidebar);
                    }
                }
                Err(problem) => {
                    let vanished = profile.is_dir() && super::confirmed_absent(file);
                    if !parsed && !vanished {
                        failure.get_or_insert(problem);
                    }
                }
            }
        }
        if pass != 0 {
            break;
        }
        stored = places_workspaces(profile);
        if stored.is_empty() {
            break;
        }
    }
    if let Some(failure) = failure {
        return Err(failure);
    }
    Ok(ZenSidebar {
        separate_essentials: separate,
        ..ZenSidebar::default()
    })
}

pub fn separate_essentials(profile: &Path) -> bool {
    let Ok(bytes) = super::read_regular(&profile.join("prefs.js"), super::PROFILE_FILE_BYTES)
    else {
        return true;
    };
    let prefs = String::from_utf8_lossy(&bytes);
    let key = "\"zen.workspaces.separate-essentials\"";
    for line in prefs.lines() {
        if line.starts_with("user_pref(") && line.contains(key) {
            return !line.replace(' ', "").contains(&format!("{key},false)"));
        }
    }
    true
}

fn default_container_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "user-context-personal" => "Personal",
        "user-context-work" => "Work",
        "user-context-banking" => "Banking",
        "user-context-shopping" => "Shopping",
        _ => return None,
    })
}

pub fn container_names(profile: &Path) -> HashMap<i64, String> {
    let Some(top) =
        crate::read_regular(&profile.join("containers.json"), crate::PROFILE_FILE_BYTES)
            .ok()
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
    else {
        return HashMap::new();
    };
    objects(top.get("identities"))
        .into_iter()
        .filter(|identity| identity.get("public").and_then(Value::as_bool) != Some(false))
        .filter_map(|identity| {
            let id = identity.get("userContextId").and_then(Value::as_i64)?;
            let name = text(identity.get("name")).or_else(|| {
                text(identity.get("l10nId"))
                    .or_else(|| text(identity.get("l10nID")))
                    .and_then(|l| default_container_name(&l).map(str::to_owned))
            })?;
            Some((id, name))
        })
        .collect()
}

fn places_workspaces(profile: &Path) -> Vec<Value> {
    let places = profile.join("places.sqlite");
    if !places.exists() {
        return Vec::new();
    }
    let Ok(db) = Snapshot::copying(&places) else {
        return Vec::new();
    };
    if !db.table_exists("zen_workspaces") {
        return Vec::new();
    }
    let mut rows: Vec<(i64, i64, Value)> = Vec::new();
    let _ = db.query("SELECT * FROM zen_workspaces", |r| {
        let Some(uuid) = r.text("uuid") else {
            return true;
        };
        let mut space = Map::new();
        space.insert("uuid".into(), json!(uuid));
        space.insert(
            "containerTabId".into(),
            json!(r.int("container_id").unwrap_or(0)),
        );
        if let Some(name) = r.text("name") {
            space.insert("name".into(), json!(name));
        }
        if let Some(icon) = r.text("icon") {
            space.insert("icon".into(), json!(icon));
        }
        if let Some(colors) = r
            .text("theme_colors")
            .and_then(|c| serde_json::from_str::<Value>(&c).ok())
        {
            space.insert("theme".into(), json!({ "gradientColors": colors }));
        }
        rows.push((
            r.int("position").unwrap_or(i64::MAX),
            r.int("created_at").unwrap_or(0),
            Value::Object(space),
        ));
        true
    });
    rows.sort_by_key(|(position, created, _)| (*position, *created));
    rows.into_iter().map(|(_, _, space)| space).collect()
}

struct Folder {
    name: String,
    parent: Option<String>,
    space: Option<String>,
    previous: Option<Option<String>>,
    live: bool,
    split: bool,
}

type Entry = (Option<String>, PinNode);

fn link(title: String, url: String) -> PinNode {
    PinNode {
        title,
        url: Some(url),
        ..PinNode::default()
    }
}

struct Tree<'a> {
    folders: &'a HashMap<String, Folder>,
    order: &'a [String],
    pins: &'a HashMap<String, Vec<Entry>>,
    placed: HashSet<String>,
}

impl Tree<'_> {
    fn insert(&self, entries: Vec<Entry>, after: &str, list: &mut Vec<Entry>) {
        match self.folders.get(after).map(|f| &f.previous) {
            Some(Some(Some(previous))) => {
                let at = list
                    .iter()
                    .rposition(|(key, _)| key.as_deref() == Some(previous))
                    .map_or(list.len(), |i| i + 1);
                list.splice(at..at, entries);
            }
            Some(Some(None)) => {
                list.splice(0..0, entries);
            }
            _ => list.extend(entries),
        }
    }

    fn contents(&mut self, id: &str, depth: usize) -> Vec<Entry> {
        let mut list = self.pins.get(id).cloned().unwrap_or_default();
        if depth >= 32 {
            return list;
        }
        let (order, folders) = (self.order, self.folders);
        for child in order {
            if folders.get(child).and_then(|f| f.parent.as_deref()) == Some(id)
                && !self.placed.contains(child)
            {
                let built = self.build(child, depth + 1);
                self.insert(built, child, &mut list);
            }
        }
        list
    }

    fn build(&mut self, id: &str, depth: usize) -> Vec<Entry> {
        let folders = self.folders;
        let Some(folder) = folders.get(id) else {
            return Vec::new();
        };
        if folder.live || !self.placed.insert(id.to_owned()) {
            return Vec::new();
        }
        let inside = self.contents(id, depth);
        if folder.split {
            return inside;
        }
        vec![(
            Some(id.to_owned()),
            PinNode {
                title: folder.name.clone(),
                children: inside.into_iter().map(|(_, n)| n).collect(),
                ..PinNode::default()
            },
        )]
    }
}

fn space_of(
    folders: &HashMap<String, Folder>,
    folder_space: &HashMap<String, String>,
    id: &str,
    depth: usize,
) -> Option<String> {
    let folder = folders.get(id).filter(|_| depth < 32)?;
    folder
        .space
        .clone()
        .or_else(|| folder_space.get(id).cloned())
        .or_else(|| {
            folder
                .parent
                .as_deref()
                .and_then(|p| space_of(folders, folder_space, p, depth + 1))
        })
}

pub fn parse(json: &[u8], profile_id: &str, stored: &[Value]) -> Result<ZenSidebar, String> {
    let top: Value =
        serde_json::from_slice(json).map_err(|_| "Zen's session store is malformed".to_owned())?;
    if !top.is_object() {
        return Err("Zen's session store is malformed".into());
    }
    let windows: Vec<&Value> = if top.get("windows").is_none() {
        vec![&top]
    } else {
        objects(top.get("windows"))
            .into_iter()
            .filter(|w| {
                ["isPopup", "isTaskbarTab", "isPrivate"]
                    .iter()
                    .all(|k| w.get(*k).and_then(Value::as_bool) != Some(true))
            })
            .collect()
    };
    let mut out = ZenSidebar::default();
    let declared: Vec<&Value> = windows
        .iter()
        .flat_map(|w| objects(w.get("spaces")))
        .collect();
    let sources: Vec<&Value> = if declared.is_empty() {
        stored.iter().collect()
    } else {
        declared
    };
    for space in sources {
        let Some(id) = text(space.get("uuid")) else {
            continue;
        };
        if out.spaces.iter().any(|s| s.id == id) {
            continue;
        }
        let colors = gradient(space.get("theme"));
        let name =
            text(space.get("name")).unwrap_or_else(|| format!("Space {}", out.spaces.len() + 1));
        out.spaces.push(SpaceSuggestion {
            id,
            name,
            color: colors.first().cloned(),
            emoji: emoji(space.get("icon")),
            profile_id: profile_id.to_owned(),
            container: container(space.get("containerTabId")),
            ..SpaceSuggestion::default()
        });
    }
    if out.spaces.is_empty() {
        return Ok(out);
    }
    let mut folders: HashMap<String, Folder> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for window in &windows {
        for f in objects(window.get("folders")) {
            let Some(id) = text(f.get("id")) else {
                continue;
            };
            if folders.contains_key(&id) {
                continue;
            }
            let previous = f
                .get("prevSiblingInfo")
                .filter(|v| v.is_object())
                .map(|info| text(info.get("id")));
            folders.insert(
                id.clone(),
                Folder {
                    name: text(f.get("name")).unwrap_or_else(|| "Folder".into()),
                    parent: text(f.get("parentId")),
                    space: text(f.get("workspaceId")),
                    previous,
                    live: f.get("isLiveFolder").and_then(Value::as_bool) == Some(true),
                    split: f.get("splitViewGroup").and_then(Value::as_bool) == Some(true),
                },
            );
            order.push(id);
        }
    }
    let space_index = |spaces: &[SpaceSuggestion], id: Option<&str>, tab_container: Option<i64>| {
        id.and_then(|id| spaces.iter().position(|s| s.id == id))
            .or_else(|| {
                tab_container.and_then(|c| spaces.iter().position(|s| s.container == Some(c)))
            })
            .unwrap_or(0)
    };
    let mut seen_tabs = HashSet::new();
    let mut essential_pages = HashSet::new();
    let mut icon_pages: HashSet<String> = HashSet::new();
    let mut root_pins: HashMap<usize, Vec<Entry>> = HashMap::new();
    let mut folder_pins: HashMap<String, Vec<Entry>> = HashMap::new();
    let mut folder_space: HashMap<String, String> = HashMap::new();
    for window in &windows {
        for tab in objects(window.get("tabs")) {
            if tab.get("zenIsEmpty").and_then(Value::as_bool) == Some(true)
                || tab.get("zenIsGlance").and_then(Value::as_bool) == Some(true)
                || text(tab.get("zenLiveFolderItemId")).is_some()
            {
                continue;
            }
            let sync_id = text(tab.get("zenSyncId")).or_else(|| text(tab.get("zenPinnedId")));
            if let Some(sync) = &sync_id
                && !seen_tabs.insert(sync.clone())
            {
                continue;
            }
            let essential = flag(tab.get("zenEssential"));
            let pinned = essential || tab.get("pinned").and_then(Value::as_bool) == Some(true);
            let Some(page) = page(tab, pinned) else {
                continue;
            };
            let Some(url) = text(page.get("url")) else {
                continue;
            };
            let title = page
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let label = text(tab.get("zenStaticLabel"));
            let workspace = text(tab.get("zenWorkspace"));
            let tab_container = container(tab.get("userContextId"));
            let image = if pinned {
                tab.get("_zenPinnedInitialState")
                    .and_then(|s| s.get("image"))
                    .or_else(|| tab.get("image"))
            } else {
                tab.get("image")
            };
            if !icon_pages.contains(&url)
                && super::is_web_url(&url)
                && let Some(png) = png(image)
                && let Some(origin) = super::favicons::origin(&url)
            {
                icon_pages.insert(url.clone());
                out.favicons.push(super::favicons::ImportedFavicon {
                    page: url.clone(),
                    icon: format!("{origin}/favicon.ico"),
                    png,
                });
            }
            if essential {
                if essential_pages.insert(format!("{} {url}", tab_container.unwrap_or(0))) {
                    out.essentials.push(ImportedTab {
                        url,
                        title,
                        pinned: true,
                        custom_title: label,
                        container: tab_container,
                        ..ImportedTab::default()
                    });
                }
            } else if pinned {
                let mut node = link(label.clone().unwrap_or_else(|| title.clone()), url);
                if label.is_some() {
                    node.page_title = Some(title);
                }
                match text(tab.get("groupId")).filter(|g| folders.contains_key(g)) {
                    Some(group) => {
                        if let Some(workspace) = &workspace {
                            folder_space
                                .entry(group.clone())
                                .or_insert_with(|| workspace.clone());
                        }
                        folder_pins.entry(group).or_default().push((sync_id, node));
                    }
                    None => {
                        let at = space_index(&out.spaces, workspace.as_deref(), tab_container);
                        root_pins.entry(at).or_default().push((sync_id, node));
                    }
                }
            } else {
                let at = space_index(&out.spaces, workspace.as_deref(), tab_container);
                out.spaces[at].tabs.push(ImportedTab {
                    url,
                    title,
                    custom_title: label,
                    last_active: tab.get("lastAccessed").and_then(Value::as_f64),
                    ..ImportedTab::default()
                });
            }
        }
    }
    let roots: Vec<String> = order
        .iter()
        .filter(|id| {
            folders
                .get(*id)
                .and_then(|f| f.parent.as_ref())
                .is_none_or(|p| !folders.contains_key(p))
        })
        .cloned()
        .collect();
    let mut tree = Tree {
        folders: &folders,
        order: &order,
        pins: &folder_pins,
        placed: HashSet::new(),
    };
    for id in roots.iter().chain(order.iter()) {
        if tree.placed.contains(id) {
            continue;
        }
        let at = space_index(
            &out.spaces,
            space_of(&folders, &folder_space, id, 0).as_deref(),
            None,
        );
        let mut list = root_pins.remove(&at).unwrap_or_default();
        let built = tree.build(id, 0);
        tree.insert(built, id, &mut list);
        root_pins.insert(at, list);
    }
    for (at, list) in root_pins {
        out.spaces[at].pinned = list.into_iter().map(|(_, n)| n).collect();
    }
    Ok(out)
}

fn page(tab: &Value, pinned: bool) -> Option<&Value> {
    if pinned
        && let Some(initial) = tab
            .get("_zenPinnedInitialState")
            .and_then(|s| s.get("entry"))
        && text(initial.get("url")).is_some()
    {
        return Some(initial);
    }
    let entries = tab.get("entries").and_then(Value::as_array)?;
    if entries.is_empty() {
        return None;
    }
    let count = entries.len() as i64;
    let index = tab
        .get("index")
        .and_then(Value::as_i64)
        .unwrap_or(count)
        .clamp(1, count);
    entries.get(index as usize - 1)
}

fn png(value: Option<&Value>) -> Option<String> {
    use base64::Engine;
    const PREFIX: &str = "data:image/png;base64,";
    let image = text(value)?;
    let limit = super::favicons::MAXIMUM_PNG_BYTES;
    if !image.starts_with(PREFIX) || image.len() > PREFIX.len() + limit.div_ceil(3) * 4 {
        return None;
    }
    let data = base64::engine::general_purpose::STANDARD
        .decode(&image[PREFIX.len()..])
        .ok()?;
    (data.len() <= limit && data.starts_with(&super::favicons::PNG_SIGNATURE))
        .then(|| base64::engine::general_purpose::STANDARD.encode(&data))
}

fn is_emoji_scalar(c: char) -> bool {
    matches!(c as u32, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2B00..=0x2BFF | 0x2300..=0x23FF | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21AA)
}

pub(crate) fn emoji(value: Option<&Value>) -> Option<String> {
    let icon = text(value)?;
    (icon.chars().count() <= 4
        && !icon.contains('/')
        && !icon.contains(':')
        && icon.chars().any(is_emoji_scalar))
    .then_some(icon)
}

fn gradient(theme: Option<&Value>) -> Vec<String> {
    let stops = objects(theme.and_then(|t| t.get("gradientColors")));
    let primary = |s: &Value| s.get("isPrimary").and_then(Value::as_bool) == Some(true);
    stops
        .iter()
        .filter(|s| primary(s))
        .chain(stops.iter().filter(|s| !primary(s)))
        .filter_map(|stop| {
            let c = stop.get("c")?;
            if let Some(parts) = c.as_array().filter(|a| a.len() >= 3) {
                let n = |i: usize| parts[i].as_f64().unwrap_or(0.0) / 255.0;
                return Some(hex(n(0), n(1), n(2)));
            }
            let css = c.as_str()?;
            (css.starts_with('#') && css.len() == 7 && u32::from_str_radix(&css[1..], 16).is_ok())
                .then(|| css.to_uppercase())
        })
        .collect()
}

fn flag(value: Option<&Value>) -> bool {
    value.and_then(Value::as_bool) == Some(true) || value.and_then(Value::as_str) == Some("true")
}

fn container(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|f| f as i64))
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
        .filter(|id| *id > 0)
}

fn objects(value: Option<&Value>) -> Vec<&Value> {
    value
        .and_then(Value::as_array)
        .map(|list| list.iter().filter(|v| v.is_object()).collect())
        .unwrap_or_default()
}

fn text(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    fn profile(id: &str) -> PathBuf {
        fixture(&format!("home/Library/Application Support/zen/{id}"))
    }

    fn titles(nodes: &[PinNode]) -> Vec<String> {
        nodes
            .iter()
            .map(|n| {
                if n.url.is_some() {
                    n.title.clone()
                } else {
                    format!("{}[{}]", n.title, titles(&n.children).join(", "))
                }
            })
            .collect()
    }

    #[cfg(unix)]
    #[test]
    fn a_prefs_file_that_never_ends_is_skipped_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let fifo =
            std::ffi::CString::new(dir.path().join("prefs.js").display().to_string()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        let path = dir.path().to_path_buf();
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(separate_essentials(&path));
        });
        assert!(
            answer
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the read gives up")
        );
    }

    #[test]
    fn a_corrupt_session_fails_only_when_no_newer_one_was_read() {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().join("zen-sessions.jsonlz4");
        let backup = dir.path().join("zen-sessions-backup/clean.jsonlz4");
        std::fs::create_dir(backup.parent().unwrap()).unwrap();
        let empty = crate::firefox::mozlz4(br#"{"spaces": [], "tabs": []}"#);
        std::fs::write(&main, b"not a session").unwrap();
        std::fs::write(&backup, &empty).unwrap();
        assert!(load(dir.path(), "zen").is_err());
        std::fs::write(&main, &empty).unwrap();
        std::fs::write(&backup, b"not a session").unwrap();
        assert_eq!(load(dir.path(), "zen"), Ok(ZenSidebar::default()));
    }

    #[test]
    fn a_broken_session_is_recovered_in_the_order_zen_uses() {
        let dir = tempfile::tempdir().unwrap();
        let backups = dir.path().join("zen-sessions-backup");
        std::fs::create_dir(&backups).unwrap();
        let session = |name: &str| {
            crate::firefox::mozlz4(
                format!(r#"{{"spaces": [{{"uuid": "a", "name": "{name}"}}], "tabs": []}}"#)
                    .as_bytes(),
            )
        };
        let found = || load(dir.path(), "zen").unwrap().spaces[0].name.clone();
        std::fs::write(dir.path().join("zen-sessions.jsonlz4"), b"cut short").unwrap();
        for file in [
            "zen-sessions-2026-12-24.jsonlz4",
            "recovery.baklz4",
            "clean.jsonlz4",
        ] {
            std::fs::write(backups.join(file), session(file)).unwrap();
            assert_eq!(found(), file);
        }
    }

    #[test]
    fn workspaces_folders_and_essentials() {
        let main = "Profiles/zen12345.Default (release)";
        let sidebar = load(&profile(main), main).unwrap();
        assert_eq!(
            sidebar
                .spaces
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Work", "Space 2"]
        );
        assert_eq!(
            sidebar
                .spaces
                .iter()
                .map(SpaceSuggestion::pinned_count)
                .collect::<Vec<_>>(),
            vec![5, 2]
        );
        assert_eq!(
            sidebar
                .spaces
                .iter()
                .map(|s| s.tabs.len())
                .collect::<Vec<_>>(),
            vec![2, 1]
        );
        let work = &sidebar.spaces[0];
        assert_eq!(work.emoji.as_deref(), Some("\u{1F4BC}"));
        assert_eq!(work.color.as_deref(), Some("#FF0080"));
        assert_eq!(sidebar.spaces[1].color.as_deref(), Some("#00FF00"));
        assert_eq!(
            titles(&work.pinned),
            vec!["Team chat", "Docs[Nested[Nested page], Left, Right, Doc A]"]
        );
        assert_eq!(work.pinned[0].page_title.as_deref(), Some("Chat"));
    }

    #[test]
    fn containers_keep_their_pins_and_essentials_apart() {
        let dir = profile("Profiles/cnt00000.Containers");
        let sidebar = load(&dir, "boxes").unwrap();
        assert_eq!(
            sidebar
                .spaces
                .iter()
                .map(|s| s.container)
                .collect::<Vec<_>>(),
            vec![None, Some(2), Some(3), None]
        );
        assert_eq!(
            sidebar
                .spaces
                .iter()
                .map(|s| titles(&s.pinned))
                .collect::<Vec<_>>(),
            vec![
                vec!["Home pin".to_owned()],
                vec!["Work pin".to_owned(), "Projects[Project]".to_owned()],
                vec!["Bank pin".to_owned(), "Lost pin".to_owned()],
                vec!["Side pin".to_owned()],
            ]
        );
        assert_eq!(
            sidebar
                .essentials
                .iter()
                .map(|t| t.container)
                .collect::<Vec<_>>(),
            vec![None, Some(2), Some(2), Some(3)]
        );
        assert!(sidebar.separate_essentials);
        let names = container_names(&dir);
        assert_eq!(names.get(&1).map(String::as_str), Some("Personal"));
        assert_eq!(names.get(&3).map(String::as_str), Some("Bank"));
    }

    #[test]
    fn workspaces_come_from_places_before_zen_kept_them_in_its_session() {
        let sidebar = load(&profile("Profiles/plc00000.Places"), "places").unwrap();
        assert_eq!(
            sidebar
                .spaces
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Home", "Lab"]
        );
        assert_eq!(sidebar.spaces[0].emoji.as_deref(), Some("\u{1F3E0}"));
        assert_eq!(sidebar.spaces[0].color.as_deref(), Some("#0080FF"));
        assert_eq!(
            titles(&sidebar.spaces[0].pinned),
            vec!["Home pin", "Reading[Read]"]
        );
        assert!(!sidebar.separate_essentials);
    }
}
