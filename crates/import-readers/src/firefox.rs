use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use import_core::BookmarkNode;
use serde_json::Value;
use zeroize::Zeroizing;

use super::chromium_secrets::Cookie;
use super::sqlite::Snapshot;
use super::{HistoryEntry, ImportedTab, ImportedTabGroup, OpenTabs, is_web_url};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub path: String,
    pub is_default: bool,
}

pub fn profiles(ini: &str) -> Vec<Profile> {
    let mut sections: Vec<(String, HashMap<String, String>)> = Vec::new();
    for raw in ini.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
            sections.push((line[1..line.len() - 1].to_owned(), HashMap::new()));
        } else if let Some((key, value)) = line.split_once('=')
            && let Some(last) = sections.last_mut()
        {
            last.1.insert(key.to_owned(), value.to_owned());
        }
    }
    let install_defaults: HashSet<&String> = sections
        .iter()
        .filter(|(name, _)| name.starts_with("Install"))
        .filter_map(|(_, values)| values.get("Default"))
        .collect();
    let mut out: Vec<Profile> = sections
        .iter()
        .filter(|(name, _)| name.starts_with("Profile"))
        .filter_map(|(_, values)| {
            let path = values.get("Path").filter(|p| !p.is_empty())?;
            let is_default = if install_defaults.is_empty() {
                values.get("Default").map(String::as_str) == Some("1")
            } else {
                install_defaults.contains(path)
            };
            Some(Profile {
                name: values.get("Name").cloned().unwrap_or_else(|| path.clone()),
                path: path.clone(),
                is_default,
            })
        })
        .collect();
    out.sort_by_key(|p| !p.is_default);
    out
}

fn unix_micros_ms(micros: i64) -> Option<f64> {
    (micros > 0)
        .then(|| micros as f64 / 1000.0)
        .and_then(super::bounded_timestamp_ms)
}

const MAX_BOOKMARK_ROWS: usize = 250_000;

const ROOTS: [(&str, &str, &str); 4] = [
    ("toolbar_____", "toolbar", "Bookmarks Toolbar"),
    ("menu________", "menu", "Bookmarks Menu"),
    ("unfiled_____", "other", "Other Bookmarks"),
    ("mobile______", "mobile", "Mobile Bookmarks"),
];

struct Row {
    id: i64,
    kind: i64,
    title: String,
    url: Option<String>,
    added: Option<f64>,
    guid: String,
}

pub fn bookmarks(places: &Path) -> Result<BookmarkNode, String> {
    let db = Snapshot::copying(places)?;
    if !db.table_exists("moz_bookmarks") {
        return Err("places.sqlite has no bookmarks".into());
    }
    let mut children: HashMap<i64, Vec<Row>> = HashMap::new();
    let mut root_id = None;
    let mut ids = HashSet::new();
    db.query(
        "SELECT b.id AS id, b.type AS type, b.parent AS parent, b.title AS title, p.url AS url, \
         b.dateAdded AS added, b.guid AS guid \
         FROM moz_bookmarks b LEFT JOIN moz_places p ON b.fk = p.id ORDER BY b.parent, b.position",
        |r| {
            let row = Row {
                id: r.int("id").unwrap_or_default(),
                kind: r.int("type").unwrap_or_default(),
                title: r.text("title").unwrap_or_default(),
                url: r.text("url"),
                added: r.int("added").and_then(unix_micros_ms),
                guid: r.text("guid").unwrap_or_default(),
            };
            if !ids.insert(row.id) || ids.len() > MAX_BOOKMARK_ROWS {
                return ids.len() <= MAX_BOOKMARK_ROWS;
            }
            if row.guid == "root________" {
                root_id = Some(row.id);
            } else {
                children
                    .entry(r.int("parent").unwrap_or_default())
                    .or_default()
                    .push(row);
            }
            true
        },
    )?;
    fn build(
        children: &HashMap<i64, Vec<Row>>,
        parent: i64,
        depth: usize,
        opened: &mut HashSet<i64>,
    ) -> Vec<BookmarkNode> {
        if depth >= 64 || !opened.insert(parent) {
            return Vec::new();
        }
        children
            .get(&parent)
            .into_iter()
            .flatten()
            .filter_map(|row| match row.kind {
                1 => {
                    let url = row.url.as_ref().filter(|u| !u.starts_with("place:"))?;
                    Some(BookmarkNode::link(
                        row.title.clone(),
                        url.clone(),
                        row.added,
                    ))
                }
                2 if !opened.contains(&row.id) => Some(BookmarkNode::folder(
                    row.title.clone(),
                    build(children, row.id, depth + 1, opened),
                    row.added,
                )),
                _ => None,
            })
            .collect()
    }
    let mut opened = HashSet::new();
    let root_id = root_id.ok_or("places.sqlite has no bookmarks root")?;
    let mut top_rows: Vec<&Row> = children.get(&root_id).into_iter().flatten().collect();
    top_rows.sort_by_key(|row| {
        ROOTS
            .iter()
            .position(|(guid, _, _)| *guid == row.guid)
            .unwrap_or(99)
    });
    let mut top = Vec::new();
    for row in top_rows {
        let Some((_, role, title)) = ROOTS.iter().find(|(guid, _, _)| *guid == row.guid) else {
            continue;
        };
        let kids = build(&children, row.id, 0, &mut opened);
        if kids.is_empty() {
            continue;
        }
        let mut folder = BookmarkNode::folder(*title, kids, row.added);
        folder.role = Some((*role).to_owned());
        top.push(folder);
    }
    Ok(BookmarkNode::folder("Bookmarks", top, None))
}

pub fn history(places: &Path) -> Result<Vec<HistoryEntry>, String> {
    let db = Snapshot::copying(places)?;
    if !db.table_exists("moz_places") {
        return Err("places.sqlite has no moz_places table".into());
    }
    let mut out = Vec::new();
    db.query(
        "SELECT url, title, visit_count, last_visit_date FROM moz_places \
         WHERE hidden = 0 AND visit_count > 0 AND last_visit_date IS NOT NULL \
         AND (url LIKE 'http://%' OR url LIKE 'https://%') ORDER BY last_visit_date DESC",
        |row| {
            if let Some(url) = row.text("url").filter(|u| is_web_url(u)) {
                out.push(HistoryEntry {
                    url,
                    title: row.text("title").unwrap_or_default(),
                    visits: row
                        .int("visit_count")
                        .unwrap_or(1)
                        .clamp(1, i64::from(u32::MAX)) as u32,
                    last_visit_ms: row
                        .int("last_visit_date")
                        .and_then(unix_micros_ms)
                        .unwrap_or(0.0),
                });
            }
            true
        },
    )?;
    Ok(out)
}

#[derive(Debug, Default)]
pub struct CookieOutcome {
    pub items: Vec<Cookie>,
    pub skipped: usize,
}

fn cookie_store(profile: &Path) -> Result<Snapshot, String> {
    Snapshot::in_memory(&profile.join("cookies.sqlite"), super::PROFILE_FILE_BYTES)
}

pub fn cookies(profile: &Path, now_ms: f64) -> Result<CookieOutcome, String> {
    let db = cookie_store(profile)?;
    if !db.table_exists("moz_cookies") {
        return Err("cookies.sqlite has no cookies".into());
    }
    let mut out = CookieOutcome::default();
    db.query("SELECT * FROM moz_cookies", |row| {
        let (Some(host), Some(name)) = (row.text("host"), row.text("name")) else {
            return true;
        };
        let (isolated, partition) =
            origin_attributes(&row.text("originAttributes").unwrap_or_default());
        if isolated {
            out.skipped += 1;
            return true;
        }
        let expiry = row
            .int("expiry")
            .filter(|e| *e > 0)
            .map(|e| e as f64)
            .map(|e| if e > 100_000_000_000.0 { e } else { e * 1000.0 });
        if expiry.is_some_and(|e| e < now_ms) {
            return true;
        }
        let secure = row.int("isSecure").unwrap_or(0) != 0;
        let scheme_map = row.int("schemeMap").unwrap_or(0);
        out.items.push(Cookie {
            domain: host,
            name,
            value: Zeroizing::new(row.text("value").unwrap_or_default()),
            path: row
                .text("path")
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| "/".into()),
            created: row.int("creationTime").and_then(unix_micros_ms),
            expires: expiry,
            last_access: row.int("lastAccessed").and_then(unix_micros_ms),
            secure,
            http_only: row.int("isHttpOnly").unwrap_or(0) != 0,
            same_site: same_site(row.int("sameSite"), row.int("rawSameSite"), secure),
            priority: "medium",
            source_scheme: if scheme_map & 2 != 0 {
                "secure"
            } else if scheme_map & 1 != 0 {
                "nonSecure"
            } else {
                "unset"
            },
            source_port: -1,
            partition: partition.map(|site| (site, false)),
        });
        true
    })?;
    Ok(out)
}

pub fn same_site(value: Option<i64>, raw: Option<i64>, secure: bool) -> &'static str {
    if let (Some(raw), Some(value)) = (raw, value)
        && raw != value
    {
        return "unspecified";
    }
    match value {
        Some(0) if secure => "none",
        Some(1) => "lax",
        Some(2) => "strict",
        _ => "unspecified",
    }
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(byte) = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

pub fn origin_attributes(suffix: &str) -> (bool, Option<String>) {
    let text = suffix.strip_prefix('^').unwrap_or(suffix);
    let mut isolated = false;
    let mut partition = None;
    for pair in text.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, percent_decoded(value)),
            None => (pair, String::new()),
        };
        if key.is_empty() {
            isolated = true;
            continue;
        }
        match key {
            "userContextId" | "privateBrowsingId" => {
                if value != "0" && !value.is_empty() {
                    isolated = true;
                }
            }
            "firstPartyDomain" | "geckoViewSessionContextId" => {
                if !value.is_empty() {
                    isolated = true;
                }
            }
            "partitionKey" => match partition_site(&value) {
                Some(site) => partition = Some(site),
                None => isolated = true,
            },
            _ => {}
        }
    }
    (isolated, partition)
}

pub fn partition_site(key: &str) -> Option<String> {
    let inner = key.strip_prefix('(')?.strip_suffix(')')?;
    let fields: Vec<&str> = inner.split(',').collect();
    if !(fields.len() == 2 || fields.len() == 3) || !(fields[0] == "https" || fields[0] == "http") {
        return None;
    }
    if fields.len() == 3 {
        let port: u32 = fields[2].parse().ok()?;
        if !(1..=65535).contains(&port) {
            return None;
        }
    }
    let host = fields[1].to_lowercase();
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || ".-_".contains(c);
    if host.is_empty() || host.starts_with('.') || host.ends_with('.') || !host.chars().all(allowed)
    {
        return None;
    }
    Some(format!("{}://{host}", fields[0]))
}

const SESSION_FILES: [&str; 3] = [
    "sessionstore-backups/recovery.jsonlz4",
    "sessionstore.jsonlz4",
    "sessionstore-backups/previous.jsonlz4",
];

pub fn session_problem(profile: &Path) -> Option<String> {
    SESSION_FILES
        .iter()
        .find_map(|name| match std::fs::metadata(profile.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Some(format!("Couldn't read {name}: {e}"))
            }
            _ => None,
        })
}

pub fn session_file(profile: &Path) -> Option<PathBuf> {
    SESSION_FILES
        .iter()
        .map(|name| profile.join(name))
        .filter_map(|path| {
            let modified = std::fs::metadata(&path).ok()?.modified().ok();
            Some((modified, path))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, path)| path)
}

pub fn decompress_mozlz4(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() <= 12 || &data[..8] != b"mozLz40\0" {
        return Err("Not a mozlz4 file".into());
    }
    let size = u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize;
    if size == 0 || size >= 1 << 30 {
        return Err("Bad mozlz4 size".into());
    }
    lz4_block(&data[12..], size).ok_or_else(|| "Couldn't decompress the session store".into())
}

fn lz4_block(src: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let mut i = 0;
    let length = |i: &mut usize, mut n: usize| -> Option<usize> {
        if n == 15 {
            loop {
                let b = *src.get(*i)?;
                *i += 1;
                n = n.checked_add(b as usize)?;
                if b != 255 {
                    break;
                }
            }
        }
        Some(n)
    };
    while i < src.len() {
        let token = src[i];
        i += 1;
        let literals = length(&mut i, (token >> 4) as usize)?;
        let end = i.checked_add(literals)?;
        out.extend_from_slice(src.get(i..end)?);
        i = end;
        if out.len() > size {
            return None;
        }
        if i >= src.len() {
            break;
        }
        let offset = u16::from_le_bytes([*src.get(i)?, *src.get(i + 1)?]) as usize;
        i += 2;
        if offset == 0 || offset > out.len() {
            return None;
        }
        let matched = length(&mut i, (token & 15) as usize)?.checked_add(4)?;
        if out.len() + matched > size {
            return None;
        }
        let start = out.len() - offset;
        for k in 0..matched {
            let byte = out[start + k];
            out.push(byte);
        }
    }
    (out.len() == size).then_some(out)
}

fn entry_index(one_based: Option<i64>, count: usize) -> usize {
    let index = one_based.unwrap_or(count as i64).clamp(1, count as i64);
    index as usize - 1
}

pub fn session(json: &[u8]) -> Result<OpenTabs, String> {
    let top: Value = serde_json::from_slice(json).map_err(|_| "Session store has no windows")?;
    let windows = top
        .get("windows")
        .and_then(Value::as_array)
        .ok_or("Session store has no windows")?;
    let mut tabs = Vec::new();
    let mut groups = Vec::new();
    for (w, window) in windows.iter().enumerate() {
        let selected = window
            .get("selected")
            .and_then(Value::as_i64)
            .map_or(0, |s| if s > 0 { s - 1 } else { -1 });
        for (position, tab) in window
            .get("tabs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
        {
            if tab.get("hidden").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let entries = tab
                .get("entries")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if entries.is_empty() {
                continue;
            }
            let entry =
                &entries[entry_index(tab.get("index").and_then(Value::as_i64), entries.len())];
            let Some(url) = entry
                .get("url")
                .and_then(Value::as_str)
                .filter(|u| !u.is_empty())
            else {
                continue;
            };
            tabs.push(ImportedTab {
                url: url.to_owned(),
                title: entry
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                pinned: tab.get("pinned").and_then(Value::as_bool).unwrap_or(false),
                group_id: tab
                    .get("groupId")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                window_index: w,
                active: position as i64 == selected,
                last_active: tab
                    .get("lastAccessed")
                    .and_then(Value::as_f64)
                    .and_then(super::bounded_timestamp_ms),
                ..ImportedTab::default()
            });
        }
        for group in window
            .get("groups")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = group.get("id").and_then(Value::as_str) else {
                continue;
            };
            groups.push(ImportedTabGroup {
                id: id.to_owned(),
                title: group
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                color: group
                    .get("color")
                    .and_then(Value::as_str)
                    .unwrap_or("grey")
                    .to_owned(),
                collapsed: group
                    .get("collapsed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
    }
    Ok(OpenTabs { tabs, groups })
}

pub fn load_session(profile: &Path) -> Result<OpenTabs, String> {
    let file = session_file(profile).ok_or_else(|| {
        session_problem(profile).unwrap_or_else(|| "No session store in this profile".to_owned())
    })?;
    let data = crate::read_regular(&file, crate::PROFILE_FILE_BYTES).map_err(|e| e.to_string())?;
    session(&decompress_mozlz4(&data)?)
}

#[cfg(test)]
pub(crate) fn mozlz4(json: &[u8]) -> Vec<u8> {
    let mut out = b"mozLz40\0".to_vec();
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.push(0xF0);
    let mut left = json.len() - 15;
    while left >= 255 {
        out.push(255);
        left -= 255;
    }
    out.push(left as u8);
    out.extend_from_slice(json);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    #[test]
    fn cookies_are_read_in_memory_with_their_unflushed_wal() {
        let made = tempfile::tempdir().unwrap();
        let profile = tempfile::tempdir().unwrap();
        let source = made.path().join("cookies.sqlite");
        let copy = profile.path().join("cookies.sqlite");
        let sql = "PRAGMA journal_mode=WAL;\
             CREATE TABLE moz_cookies(host TEXT, name TEXT, value TEXT, path TEXT, expiry INTEGER, originAttributes TEXT);\
             INSERT INTO moz_cookies VALUES ('.example.com', 'checkpointed', 'one', '/', 0, '');\
             PRAGMA wal_checkpoint(TRUNCATE);\
             INSERT INTO moz_cookies VALUES ('.example.com', 'only_in_wal', 'two', '/', 0, '');";
        crate::sqlite::write_database_then(&source, sql, || {
            std::fs::copy(&source, &copy).unwrap();
            std::fs::copy(
                format!("{}-wal", source.display()),
                format!("{}-wal", copy.display()),
            )
            .unwrap();
        });
        assert!(
            std::fs::metadata(format!("{}-wal", copy.display()))
                .unwrap()
                .len()
                > 0
        );
        assert!(!cookie_store(profile.path()).unwrap().on_disk());
        let names: Vec<String> = cookies(profile.path(), 0.0)
            .unwrap()
            .items
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, ["checkpointed", "only_in_wal"]);
    }

    fn firefox() -> PathBuf {
        fixture("home/Library/Application Support/Firefox")
    }

    #[test]
    fn repeated_bookmark_ids_cannot_multiply_the_tree() {
        let dir = tempfile::tempdir().unwrap();
        let places = dir.path().join("places.sqlite");
        let mut sql = String::from(
            "CREATE TABLE moz_bookmarks(id INTEGER, type INTEGER, parent INTEGER, position INTEGER, \
             title TEXT, fk INTEGER, dateAdded INTEGER, guid TEXT);\
             CREATE TABLE moz_places(id INTEGER, url TEXT);\
             INSERT INTO moz_places VALUES (1, 'https://deep.example/');\
             INSERT INTO moz_bookmarks VALUES (1, 2, 0, 0, '', NULL, 0, 'root________');\
             INSERT INTO moz_bookmarks VALUES (2, 2, 1, 0, 'Toolbar', NULL, 0, 'toolbar_____');",
        );
        for level in 0..6 {
            let parent = if level == 0 { 2 } else { 9 + level };
            for copy in 0..20 {
                sql.push_str(&format!(
                    "INSERT INTO moz_bookmarks VALUES ({}, 2, {parent}, {copy}, 'F', NULL, 0, 'f{level}');",
                    10 + level
                ));
            }
        }
        sql.push_str("INSERT INTO moz_bookmarks VALUES (100, 1, 15, 0, 'Deep', 1, 0, 'deep');");
        crate::sqlite::write_database(&places, &sql);
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(bookmarks(&places).map(|tree| tree.link_count()));
        });
        let links = answer
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the tree stays small");
        assert_eq!(links.unwrap(), 1);
    }

    #[test]
    fn profiles_ini_lists_the_install_default_first() {
        let ini = std::fs::read_to_string(firefox().join("profiles.ini")).unwrap();
        let list = profiles(&ini);
        assert_eq!(list[0].path, "Profiles/abcd1234.default-release");
        assert!(list[0].is_default);
        assert!(list.iter().any(|p| p.name == "Work" && !p.is_default));
        assert!(list.iter().any(|p| p.path.starts_with('/')));
    }

    #[test]
    fn a_firefox_profile_brings_bookmarks_history_tabs_and_cookies() {
        let profile = firefox().join("Profiles/abcd1234.default-release");
        let tree = bookmarks(&profile.join("places.sqlite")).unwrap();
        assert_eq!(tree.link_count(), 4);
        assert!(tree.children.iter().flatten().all(|c| c.role.is_some()));
        assert_eq!(history(&profile.join("places.sqlite")).unwrap().len(), 4);
        assert_eq!(load_session(&profile).unwrap().tabs.len(), 3);
        let cookies = cookies(&profile, state::store::now_ms() as f64).unwrap();
        assert_eq!(cookies.items.len(), 6);
        assert!(cookies.skipped > 0);
    }

    #[test]
    fn session_stores_decompress_and_list_tabs() {
        let json = br#"{"windows":[{"selected":2,"tabs":[
            {"entries":[{"url":"https://a.example/","title":"A"}],"index":1,"pinned":true},
            {"entries":[{"url":"https://b.example/","title":"B"},{"url":"https://c.example/","title":"C"}],"index":2},
            {"hidden":true,"entries":[{"url":"https://h.example/"}]}
        ],"groups":[{"id":"g","name":"Work","color":"blue"}]}]}"#;
        let tabs = session(&decompress_mozlz4(&mozlz4(json)).unwrap()).unwrap();
        assert_eq!(tabs.tabs.len(), 2);
        assert!(tabs.tabs[0].pinned);
        assert_eq!(tabs.tabs[1].url, "https://c.example/");
        assert!(tabs.tabs[1].active);
        assert_eq!(tabs.groups[0].title, "Work");
        assert!(decompress_mozlz4(b"not lz4 at all").is_err());
    }

    #[test]
    fn lz4_matches_copy_earlier_output() {
        let mut block = vec![0x44];
        block.extend_from_slice(b"abcd");
        block.extend_from_slice(&4u16.to_le_bytes());
        block.push(0x10);
        block.push(b'!');
        assert_eq!(
            lz4_block(&block, 13).as_deref(),
            Some(&b"abcdabcdabcd!"[..])
        );
        assert!(lz4_block(&block, 14).is_none());
    }

    #[test]
    fn isolated_cookies_are_skipped_and_partitions_kept() {
        assert_eq!(origin_attributes("^userContextId=2"), (true, None));
        assert_eq!(origin_attributes("^privateBrowsingId=0"), (false, None));
        assert_eq!(
            origin_attributes("^partitionKey=%28https%2Cexample.com%29"),
            (false, Some("https://example.com".into()))
        );
        assert!(origin_attributes("^partitionKey=bogus").0);
        assert_eq!(same_site(Some(0), Some(0), true), "none");
        assert_eq!(same_site(Some(1), Some(2), true), "unspecified");
    }
}
