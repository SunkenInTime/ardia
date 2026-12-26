use std::path::{Path, PathBuf};

use ardia_import_core::BookmarkNode;
use ardia_state::import::{BookmarkSource, import_bookmarks_bytes};
use serde_json::Value;

use crate::plist::{COCOA_EPOCH_SECONDS, Plist, parse_binary};
use crate::sqlite::Snapshot;
use crate::{Credential, HistoryEntry, is_web_url};

pub const FULL_DISK_ACCESS_NEEDED: &str = "Ardia needs Full Disk Access to read Safari's data.";
pub const NOT_AN_EXPORT: &str =
    "This doesn't look like a Safari export. Choose the .zip file Safari saved.";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SafariProfile {
    pub name: Option<String>,
    pub history: Vec<HistoryEntry>,
    pub extensions: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SafariData {
    pub bookmarks: Option<BookmarkNode>,
    pub bookmarks_problem: Option<String>,
    pub credentials: Vec<Credential>,
    pub cards: Vec<crate::ImportedCard>,
    pub profiles: Vec<SafariProfile>,
    pub warnings: Vec<String>,
}

impl SafariData {
    pub fn history(&self) -> Vec<HistoryEntry> {
        self.profiles
            .iter()
            .find(|p| p.name.is_none())
            .or_else(|| self.profiles.first())
            .map(|p| p.history.clone())
            .unwrap_or_default()
    }

    fn profile_mut(&mut self, name: Option<String>) -> &mut SafariProfile {
        match self.profiles.iter().position(|p| p.name == name) {
            Some(index) => &mut self.profiles[index],
            None => {
                self.profiles.push(SafariProfile {
                    name,
                    ..SafariProfile::default()
                });
                self.profiles.last_mut().expect("just pushed")
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafariTab {
    pub url: String,
    pub title: String,
    pub window: usize,
    pub active: bool,
}

pub fn tabs(file: &Path) -> Vec<SafariTab> {
    let Some(top) = crate::pulse::read(file)
        .ok()
        .and_then(|bytes| parse_binary(&bytes))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (window, entry) in top
        .get("SessionWindows")
        .map(Plist::as_array)
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        let selected = entry
            .get("SelectedTabIndex")
            .and_then(Plist::as_int)
            .unwrap_or(0);
        for (index, tab) in entry
            .get("TabStates")
            .map(Plist::as_array)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let Some(url) = tab
                .get("TabURL")
                .and_then(Plist::as_str)
                .filter(|u| is_web_url(u))
            else {
                continue;
            };
            out.push(SafariTab {
                url: url.to_owned(),
                title: tab
                    .get("TITLE")
                    .and_then(Plist::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                window,
                active: index as i64 == selected,
            });
        }
    }
    out
}

pub fn directory(home: &Path) -> PathBuf {
    home.join("Library/Safari")
}

pub fn has_access(home: &Path) -> bool {
    let dir = directory(home);
    ["Bookmarks.plist", "History.db"]
        .iter()
        .map(|name| dir.join(name))
        .filter(|file| file.exists())
        .any(|file| std::fs::File::open(file).is_ok())
}

fn role(mut node: BookmarkNode, source: &Plist) -> BookmarkNode {
    let id = source
        .get("WebBookmarkIdentifier")
        .or_else(|| source.get("Title"))
        .and_then(Plist::as_str)
        .unwrap_or_default();
    let (role, title) = match id {
        "BookmarksBar" => ("toolbar", Some("Bookmarks Bar")),
        "BookmarksMenu" => ("menu", Some("Bookmarks Menu")),
        "com.apple.ReadingList" => ("readingList", Some("Reading List")),
        _ => ("other", None),
    };
    node.role = Some(role.to_owned());
    if let Some(title) = title {
        node.title = title.to_owned();
    }
    node
}

fn bookmark(source: &Plist) -> Option<BookmarkNode> {
    bookmark_at(source, 0)
}

fn bookmark_at(source: &Plist, depth: usize) -> Option<BookmarkNode> {
    if depth >= 64 {
        return None;
    }
    match source.get("WebBookmarkType").and_then(Plist::as_str)? {
        "WebBookmarkTypeLeaf" => {
            let url = source
                .get("URLString")
                .and_then(Plist::as_str)
                .filter(|u| !u.is_empty())?;
            let title = source
                .get("URIDictionary")
                .and_then(|d| d.get("title"))
                .and_then(Plist::as_str)
                .unwrap_or(url);
            let added = source
                .get("ReadingList")
                .and_then(|r| r.get("DateAdded"))
                .and_then(Plist::unix_ms)
                .and_then(crate::bounded_timestamp_ms);
            Some(BookmarkNode::link(title, url, added))
        }
        "WebBookmarkTypeList" => {
            let kids: Vec<BookmarkNode> = source
                .get("Children")
                .map(Plist::as_array)
                .unwrap_or_default()
                .iter()
                .filter_map(|child| bookmark_at(child, depth + 1))
                .collect();
            if kids.is_empty() && source.get("WebBookmarkIdentifier").is_some() {
                return None;
            }
            let title = source
                .get("Title")
                .and_then(Plist::as_str)
                .unwrap_or_default();
            Some(BookmarkNode::folder(title, kids, None))
        }
        _ => None,
    }
}

pub fn bookmarks(file: &Path) -> Result<BookmarkNode, String> {
    let bytes = crate::pulse::read(file).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "No Safari bookmarks".to_owned()
        } else {
            format!("Couldn't read Bookmarks.plist: {e}")
        }
    })?;
    let top = parse_binary(&bytes).ok_or("Bookmarks.plist isn't a Safari bookmarks file")?;
    let children = top
        .get("Children")
        .map(Plist::as_array)
        .unwrap_or_default()
        .iter()
        .filter_map(|child| bookmark(child).map(|node| role(node, child)))
        .collect();
    Ok(BookmarkNode::folder("Bookmarks", children, None))
}

pub fn history(file: &Path) -> Result<Vec<HistoryEntry>, String> {
    if !file.exists() {
        return Err("No Safari history".into());
    }
    let db = Snapshot::copying(file)?;
    if !db.table_exists("history_items") || !db.table_exists("history_visits") {
        return Err("History.db isn't a Safari history database".into());
    }
    let sql = "SELECT i.url AS url, i.visit_count AS visit_count, MAX(v.visit_time) AS visit_time, \
               (SELECT title FROM history_visits WHERE history_item = i.id AND title IS NOT NULL \
                ORDER BY visit_time DESC LIMIT 1) AS title \
               FROM history_items i JOIN history_visits v ON v.history_item = i.id \
               GROUP BY i.id ORDER BY visit_time DESC";
    let mut out = Vec::new();
    db.query(sql, |row| {
        if let Some(url) = row.text("url").filter(|u| is_web_url(u)) {
            let seconds = row.int("visit_time").unwrap_or(0);
            out.push(HistoryEntry {
                url,
                title: row.text("title").unwrap_or_default(),
                visits: row
                    .int("visit_count")
                    .unwrap_or(1)
                    .clamp(1, i64::from(u32::MAX)) as u32,
                last_visit_ms: if seconds > 0 {
                    crate::bounded_timestamp_ms((seconds as f64 + COCOA_EPOCH_SECONDS) * 1000.0)
                        .unwrap_or(0.0)
                } else {
                    0.0
                },
            });
        }
        true
    })?;
    Ok(out)
}

pub fn profile_name(file: &str) -> Option<String> {
    let stem = Path::new(file).file_stem()?.to_string_lossy().into_owned();
    for separator in [" - ", "_"] {
        if let Some(at) = stem.find(separator) {
            let name = stem[at + separator.len()..].trim();
            return (!name.is_empty()).then(|| name.to_owned());
        }
    }
    None
}

pub fn export_history(rows: &[Value]) -> Vec<HistoryEntry> {
    let mut out: Vec<HistoryEntry> = rows
        .iter()
        .filter_map(|row| {
            let url = row.get("url")?.as_str().filter(|u| is_web_url(u))?;
            if row.get("destination_url").is_some() {
                return None;
            }
            let micros = row.get("time_usec").and_then(Value::as_i64).unwrap_or(0);
            let visits = row
                .get("visit_count")
                .or_else(|| row.get("visits_count"))
                .and_then(Value::as_u64)
                .unwrap_or(1);
            Some(HistoryEntry {
                url: url.to_owned(),
                title: row
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                visits: visits.clamp(1, u64::from(u32::MAX)) as u32,
                last_visit_ms: if micros > 0 {
                    crate::bounded_timestamp_ms(micros as f64 / 1000.0).unwrap_or(0.0)
                } else {
                    0.0
                },
            })
        })
        .collect();
    out.sort_by(|a, b| b.last_visit_ms.total_cmp(&a.last_visit_ms));
    out
}

fn names_bookmarks(name: &str) -> bool {
    let file = Path::new(name);
    let html = file
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    html && file
        .file_stem()
        .is_some_and(|stem| stem.to_string_lossy().to_lowercase().contains("bookmark"))
}

pub fn parse_export(mut files: Vec<(String, Vec<u8>)>) -> Result<SafariData, String> {
    files.retain(|(name, _)| !name.starts_with('.'));
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = SafariData::default();
    let mut recognised = false;
    for (name, data) in files {
        let ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "html" | "htm" => {
                let text = String::from_utf8_lossy(&data);
                if !text.to_lowercase().contains("netscape-bookmark-file") {
                    if names_bookmarks(&name) {
                        let problem = format!("Couldn't read {name}: it isn't a bookmarks file");
                        out.bookmarks_problem.get_or_insert_with(|| problem.clone());
                        out.warnings.push(problem);
                    }
                    continue;
                }
                recognised = true;
                match import_bookmarks_bytes(BookmarkSource::NetscapeHtml, &data) {
                    Ok(parsed) => match out.bookmarks.as_mut() {
                        None => out.bookmarks = Some(parsed),
                        Some(existing) => existing
                            .children
                            .get_or_insert_with(Vec::new)
                            .extend(parsed.children.unwrap_or_default()),
                    },
                    Err(problem) => {
                        let problem = format!("Couldn't read {name}: {problem}");
                        out.bookmarks_problem.get_or_insert_with(|| problem.clone());
                        out.warnings.push(problem);
                    }
                }
            }
            "csv" => {
                recognised = true;
                let text = String::from_utf8_lossy(&data);
                match crate::csv::passwords(&text) {
                    Ok((found, _)) => out.credentials.extend(found),
                    Err(problem) => out
                        .warnings
                        .push(format!("Couldn't read {name}: {problem}")),
                }
            }
            "json" => {
                if data.windows(15).any(|w| w == b"\"payment_cards\"") {
                    recognised = true;
                    match crate::payment_cards(&data) {
                        Ok(found) => out.cards.extend(found),
                        Err(problem) => out
                            .warnings
                            .push(format!("Couldn't read {name}: {problem}")),
                    }
                    continue;
                }
                let Ok(top) = serde_json::from_slice::<Value>(&data) else {
                    out.warnings.push(format!("Couldn't read {name}"));
                    continue;
                };
                let kind = top
                    .pointer("/metadata/data_type")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        if top.get("history").is_some() {
                            "history".into()
                        } else if top.get("extensions").is_some() {
                            "extensions".into()
                        } else {
                            String::new()
                        }
                    });
                let profile = profile_name(&name);
                match kind.as_str() {
                    "history" => {
                        recognised = true;
                        let rows = top
                            .get("history")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        let entries = export_history(&rows);
                        out.profile_mut(profile).history.extend(entries);
                    }
                    "extensions" => {
                        recognised = true;
                        let names: Vec<String> = top
                            .get("extensions")
                            .and_then(Value::as_array)
                            .map(|list| {
                                list.iter()
                                    .filter_map(|e| {
                                        e.get("display_name")?.as_str().map(str::to_owned)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        out.profile_mut(profile).extensions.extend(names);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if !recognised {
        return Err(NOT_AN_EXPORT.into());
    }
    Ok(out)
}

#[derive(Default)]
struct ExportFolder {
    folders: Vec<PathBuf>,
    files: Vec<(String, Vec<u8>)>,
    unread: Vec<(PathBuf, String)>,
    unread_bookmarks: Option<String>,
}

impl ExportFolder {
    fn read(root: &Path) -> std::io::Result<Self> {
        let mut found = Self::default();
        found.add(root, std::fs::read_dir(root)?);
        while let Some(folder) = found.folders.pop() {
            match std::fs::read_dir(&folder) {
                Ok(entries) => found.add(&folder, entries),
                Err(error) => found.miss(&folder, &error),
            }
        }
        Ok(found)
    }

    fn add(
        &mut self,
        folder: &Path,
        entries: impl IntoIterator<Item = std::io::Result<std::fs::DirEntry>>,
    ) {
        for entry in entries {
            if let Err(error) = entry.and_then(|entry| self.add_entry(&entry)) {
                self.miss(folder, &error);
            }
        }
    }

    fn add_entry(&mut self, entry: &std::fs::DirEntry) -> std::io::Result<()> {
        let (path, kind) = (entry.path(), entry.file_type()?);
        if kind.is_dir() {
            self.folders.push(path);
        } else if kind.is_file() {
            let name = name_of(&path);
            match crate::pulse::read(&path) {
                Ok(bytes) => self.files.push((name, bytes)),
                Err(error) if names_bookmarks(&name) => {
                    let problem = unread_problem(&path, &error);
                    self.unread_bookmarks = self.unread_bookmarks.take().or(problem);
                }
                Err(error) if in_an_export(&name) => self.miss(&path, &error),
                Err(_) => {}
            }
        }
        Ok(())
    }

    fn miss(&mut self, path: &Path, error: &std::io::Error) {
        if self.unread.iter().all(|(unread, _)| unread != path) {
            let problem = unread_problem(path, error);
            self.unread
                .extend(problem.map(|problem| (path.to_path_buf(), problem)));
        }
    }
}

fn unread_problem(path: &Path, error: &std::io::Error) -> Option<String> {
    let name = name_of(path);
    let matters = !name.starts_with('.') && error.kind() != std::io::ErrorKind::NotFound;
    matters.then(|| format!("Couldn't read {name}: {error}"))
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn in_an_export(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|ext| {
        ["html", "htm", "csv", "json"]
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

pub fn load_export(path: &Path) -> Result<SafariData, String> {
    let name = name_of(path);
    if !path.exists() {
        return Err(format!("{name} doesn't exist"));
    }
    let mut found = ExportFolder::default();
    if path.is_dir() {
        found = ExportFolder::read(path).map_err(|e| format!("Couldn't read {name}: {e}"))?;
    } else {
        let data = crate::pulse::read(path).map_err(|e| format!("Couldn't read {name}: {e}"))?;
        let archive = crate::zip::Archive::open(&data)?;
        for entry in &archive.entries {
            if entry.name.ends_with('/') || entry.name.starts_with("__MACOSX/") {
                continue;
            }
            let base = entry
                .name
                .rsplit('/')
                .next()
                .unwrap_or(&entry.name)
                .to_owned();
            found.files.push((base, archive.extract(entry)?));
        }
    }
    let problems = found.unread.into_iter().map(|(_, problem)| problem);
    let mut unread: Vec<String> = problems.collect();
    let first = found.unread_bookmarks.iter().chain(&unread).next();
    let mut data = parse_export(found.files).map_err(|e| first.cloned().unwrap_or(e))?;
    data.warnings.append(&mut unread);
    if let Some(problem) = found.unread_bookmarks {
        data.bookmarks = None;
        data.warnings.push(problem.clone());
        data.bookmarks_problem = Some(problem);
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    #[test]
    fn direct_bookmarks_keep_roles_titles_and_reading_list_dates() {
        let tree = bookmarks(&fixture("home/Library/Safari/Bookmarks.plist")).unwrap();
        let roles: Vec<Option<&str>> = tree
            .children
            .as_ref()
            .unwrap()
            .iter()
            .map(|c| c.role.as_deref())
            .collect();
        assert!(roles.contains(&Some("toolbar")));
        assert!(roles.contains(&Some("readingList")));
        let bar = &tree.children.as_ref().unwrap()[0];
        assert_eq!(bar.title, "Bookmarks Bar");
        assert!(tree.link_count() >= 3);
        let reading = tree
            .children
            .as_ref()
            .unwrap()
            .iter()
            .find(|c| c.role.as_deref() == Some("readingList"))
            .unwrap();
        assert!(reading.children.as_ref().unwrap()[0].date_added.is_some());
    }

    #[test]
    fn last_session_tabs_are_read_per_window() {
        let found = tabs(&fixture("home/Library/Safari/LastSession.plist"));
        assert!(!found.is_empty());
        assert!(found.iter().all(|t| is_web_url(&t.url)));
        assert!(tabs(&fixture("nope.plist")).is_empty());
    }

    #[test]
    fn direct_history_reads_web_urls_newest_first() {
        let entries = history(&fixture("home/Library/Safari/History.db")).unwrap();
        assert!(!entries.is_empty());
        assert!(entries.iter().all(|e| is_web_url(&e.url) && e.visits >= 1));
        assert!(
            entries
                .windows(2)
                .all(|w| w[0].last_visit_ms >= w[1].last_visit_ms)
        );
    }

    #[test]
    fn the_export_reads_the_same_from_the_zip_and_the_folder() {
        for path in ["safari/Safari Export", "safari/Safari Export.zip"] {
            let data = load_export(&fixture(path)).unwrap();
            assert!(
                data.bookmarks.as_ref().is_some_and(|b| b.link_count() > 0),
                "{path}"
            );
            assert!(!data.credentials.is_empty());
            assert!(data.history().iter().all(|e| is_web_url(&e.url)));
            assert!(
                !data
                    .history()
                    .iter()
                    .any(|e| e.url == "https://maps.apple.example/"),
                "redirect sources are skipped"
            );
            assert!(
                data.profiles
                    .iter()
                    .any(|p| p.name.as_deref() == Some("Work"))
            );
            assert!(
                data.profiles
                    .iter()
                    .any(|p| p.extensions.contains(&"Example Blocker".to_owned()))
            );
        }
        assert_eq!(
            load_export(&fixture("safari/not-an-export.zip")).unwrap_err(),
            NOT_AN_EXPORT
        );
    }

    #[test]
    fn the_export_imports_the_unnamed_profiles_history_only() {
        let data = load_export(&fixture("safari/Safari Export")).unwrap();
        let work = data
            .profiles
            .iter()
            .find(|p| p.name.as_deref() == Some("Work"))
            .unwrap();
        let main = data.profiles.iter().find(|p| p.name.is_none()).unwrap();
        assert_eq!(data.history(), main.history);
        assert!(
            work.history
                .iter()
                .all(|w| !data.history().iter().any(|e| e.url == w.url))
        );
        let only_work = SafariData {
            profiles: vec![work.clone()],
            ..SafariData::default()
        };
        assert_eq!(only_work.history(), work.history);
    }

    #[test]
    fn an_export_bookmarks_file_that_isnt_one_is_a_bookmarks_problem() {
        for bytes in [Vec::new(), b"<html><body>cut off".to_vec()] {
            let data = parse_export(vec![
                ("Bookmarks.html".into(), bytes),
                (
                    "Passwords.csv".into(),
                    b"Title,URL,Username,Password,Notes,OTPAuth\n".to_vec(),
                ),
            ])
            .unwrap();
            assert!(data.bookmarks.is_none());
            assert!(data.bookmarks_problem.is_some());
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_export_folder_with_an_unreadable_bookmarks_file_is_a_bookmarks_problem() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Passwords.csv"),
            b"Title,URL,Username,Password,Notes,OTPAuth\n",
        )
        .unwrap();
        let file = dir.path().join("Bookmarks.html");
        std::fs::write(&file, b"<!DOCTYPE NETSCAPE-Bookmark-file-1>").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&file).is_ok() {
            eprintln!("skipped: a file stays readable with no permissions (running as root?)");
            return;
        }
        let data = load_export(dir.path()).unwrap();
        assert!(data.bookmarks.is_none());
        assert!(data.bookmarks_problem.is_some());
        std::fs::remove_file(&file).unwrap();
        let data = load_export(dir.path()).unwrap();
        assert!(data.bookmarks_problem.is_none());
    }

    #[test]
    fn a_bookmarks_file_gone_mid_read_is_no_problem_but_an_unreadable_one_is() {
        let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let problem = |name: &str, error| unread_problem(Path::new(name), error);
        assert_eq!(problem("Bookmarks.html", &gone), None);
        assert!(problem("Bookmarks.html", &denied).is_some());
        assert!(problem("Passwords.csv", &denied).is_some());
        assert_eq!(problem(".DS_Store", &denied), None);
    }

    #[test]
    fn an_export_folder_that_cant_be_read_to_the_end_says_so() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Passwords.csv"), b"Title,URL\n").unwrap();
        let folder = Path::new("/exports/Safari Export");
        let whole = || std::fs::read_dir(dir.path()).unwrap();
        for (broken, unread) in [(false, 0), (true, 1)] {
            let failed = broken.then(|| Err(std::io::Error::other("read failed")));
            let mut found = ExportFolder::default();
            found.add(folder, whole().chain(failed));
            assert_eq!(found.files.len(), 1);
            assert_eq!(found.unread.len(), unread);
            assert!(
                found
                    .unread
                    .iter()
                    .all(|(_, p)| p.contains("Safari Export"))
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn each_unread_file_counts_and_a_folder_is_never_a_bookmarks_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bookmarks = b"<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p><DT><A HREF=\"https://a.example/\">A</A></DL><p>";
        std::fs::write(dir.path().join("Bookmarks.html"), bookmarks).unwrap();
        let histories = ["A", "B"].map(|name| dir.path().join(name).join("History.json"));
        for file in &histories {
            std::fs::create_dir(file.parent().unwrap()).unwrap();
            std::fs::write(file, r#"{"history":[]}"#).unwrap();
        }
        let folder = dir.path().join("Old Bookmarks.html");
        std::fs::create_dir(&folder).unwrap();
        let mode = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        histories.iter().for_each(|file| mode(file, 0o000));
        mode(&folder, 0o000);
        if std::fs::read(&histories[0]).is_ok() {
            eprintln!("skipped: a file stays readable with no permissions (running as root?)");
            mode(&folder, 0o755);
            return;
        }
        let data = load_export(dir.path()).unwrap();
        mode(&folder, 0o755);
        assert!(data.bookmarks.is_some() && data.bookmarks_problem.is_none());
        let named = |name| data.warnings.iter().filter(|w| w.contains(name)).count();
        assert_eq!((named("History.json"), named("Old Bookmarks.html")), (2, 1));
        assert_eq!(data.warnings.len(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn unread_files_and_folders_of_an_export_are_warnings() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let bookmarks = b"<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p><DT><A HREF=\"https://a.example/\">A</A></DL><p>";
        let passwords = b"Title,URL,Username,Password,Notes,OTPAuth\n";
        let work = dir.path().join("Work");
        std::fs::create_dir(&work).unwrap();
        std::fs::write(work.join("Bookmarks.html"), bookmarks).unwrap();
        let locked = [dir.path().join("Passwords.csv"), work.clone()];
        std::fs::write(&locked[0], passwords).unwrap();
        std::fs::write(dir.path().join("Notes.txt"), b"mine").unwrap();
        let mode = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        assert_eq!(load_export(dir.path()).unwrap().warnings, [""; 0]);
        mode(&dir.path().join("Notes.txt"), 0o000);
        locked.iter().for_each(|path| mode(path, 0o000));
        if std::fs::read(&locked[0]).is_ok() {
            eprintln!("skipped: a file stays readable with no permissions (running as root?)");
            mode(&work, 0o755);
            return;
        }
        let nothing_else = load_export(dir.path()).err();
        std::fs::write(dir.path().join("Bookmarks.html"), bookmarks).unwrap();
        let data = load_export(dir.path()).unwrap();
        mode(&work, 0o755);
        assert!(nothing_else.is_some_and(|problem| problem.starts_with("Couldn't read ")));
        assert!(data.bookmarks.is_some());
        let named = |name| data.warnings.iter().any(|w| w.contains(name));
        assert_eq!(data.warnings.len(), 2, "{:?}", data.warnings);
        assert!(named("Passwords.csv") && named("Work"));
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_bookmarks_file_fails_beside_one_that_loads() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Bookmarks-Personal.html"),
            b"<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p><DT><A HREF=\"https://a.example/\">A</A></DL><p>",
        )
        .unwrap();
        let work = dir.path().join("Bookmarks-Work.html");
        std::fs::write(&work, b"<!DOCTYPE NETSCAPE-Bookmark-file-1>").unwrap();
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&work).is_ok() {
            eprintln!("skipped: a file stays readable with no permissions (running as root?)");
            return;
        }
        let data = load_export(dir.path()).unwrap();
        assert!(data.bookmarks.is_none());
        assert!(
            data.bookmarks_problem
                .as_deref()
                .is_some_and(|p| p.contains("Bookmarks-Work.html"))
        );
        std::fs::remove_file(&work).unwrap();
        let data = load_export(dir.path()).unwrap();
        assert!(data.bookmarks.is_some_and(|b| b.link_count() == 1));
        assert!(data.bookmarks_problem.is_none());
    }

    #[test]
    fn an_export_without_a_bookmarks_file_has_no_bookmarks_problem() {
        let data = parse_export(vec![(
            "Passwords.csv".into(),
            b"Title,URL,Username,Password,Notes,OTPAuth\n".to_vec(),
        )])
        .unwrap();
        assert!(data.bookmarks.is_none());
        assert!(data.bookmarks_problem.is_none());
    }

    #[test]
    fn export_profile_names_come_from_file_names() {
        assert_eq!(profile_name("History_Work.json"), Some("Work".into()));
        assert_eq!(
            profile_name("History - Personal.json"),
            Some("Personal".into())
        );
        assert_eq!(profile_name("History.json"), None);
    }
}
