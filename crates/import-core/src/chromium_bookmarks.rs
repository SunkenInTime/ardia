use serde_json::{Map, Value};

use crate::bookmark::BookmarkNode;
use crate::error::ImportError;
use crate::json;

pub const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_FOLDER_DEPTH: usize = 64;
pub const MAX_NODES: usize = 250_000;
pub const MAX_JSON_DEPTH: usize = 200;

const WEBKIT_EPOCH_OFFSET_MICROS: i64 = 11_644_473_600_000_000;
const TOP_TITLE: &str = "Bookmarks";
const ROOTS: [(&str, &str, &str); 3] = [
    ("bookmark_bar", "toolbar", "Bookmarks Bar"),
    ("other", "other", "Other Bookmarks"),
    ("synced", "mobile", "Mobile Bookmarks"),
];
const OPERA_FOLDERS: &str = "custom_root";
const OPERA_COMPUTER_MARK: &str = "speed_dial_root_folder_guid";
const OPERA_ROOTS: [(&str, &str, &str); 5] = [
    ("speedDial", "speedDial", "Speed Dials"),
    ("unsorted", "unsorted", "Unsorted Bookmarks"),
    ("userRoot", "userRoot", "Other Bookmarks"),
    ("pinboard", "pinboard", "Pinboard"),
    (
        "unsyncedPinboard",
        "unsyncedPinboard",
        "Unsynchronized Pinboard",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_input_bytes: usize,
    pub max_folder_depth: usize,
    pub max_nodes: usize,
    pub max_json_depth: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_input_bytes: MAX_INPUT_BYTES,
            max_folder_depth: MAX_FOLDER_DEPTH,
            max_nodes: MAX_NODES,
            max_json_depth: MAX_JSON_DEPTH,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileFile<'a> {
    Missing,
    Bytes(&'a [u8]),
    Oversized,
}

impl<'a> ProfileFile<'a> {
    fn readable(self, limits: &Limits) -> Option<Result<&'a [u8], ImportError>> {
        match self {
            ProfileFile::Missing => None,
            ProfileFile::Bytes(bytes) if bytes.len() <= limits.max_input_bytes => Some(Ok(bytes)),
            ProfileFile::Bytes(_) | ProfileFile::Oversized => Some(Err(ImportError::TooLarge)),
        }
    }
}

pub fn chromium_bookmarks(
    bookmarks: ProfileFile<'_>,
    account_bookmarks: ProfileFile<'_>,
) -> Result<BookmarkNode, ImportError> {
    chromium_bookmarks_with(bookmarks, account_bookmarks, &Limits::default())
}

pub fn chromium_bookmarks_with(
    bookmarks: ProfileFile<'_>,
    account_bookmarks: ProfileFile<'_>,
    limits: &Limits,
) -> Result<BookmarkNode, ImportError> {
    let local = bookmarks.readable(limits);
    let account = account_bookmarks.readable(limits);
    if local.is_none() && account.is_none() {
        return Err(ImportError::NotFound);
    }
    let mut nodes = 0usize;
    let (mut tree, local_opera) = match local {
        Some(bytes) => roots(bytes?, limits, &mut nodes).ok_or(ImportError::Unreadable)?,
        None => Default::default(),
    };
    let (extra, account_opera) = account
        .and_then(Result::ok)
        .and_then(|bytes| roots(bytes, limits, &mut nodes))
        .unwrap_or_default();
    join(&mut tree, extra);
    for opera in [local_opera, account_opera].iter().flatten() {
        if let Some(opera) = opera.as_object() {
            join(&mut tree, folders(opera, &OPERA_ROOTS, limits, &mut nodes));
        }
    }
    Ok(BookmarkNode::folder(TOP_TITLE, tree, None))
}

pub fn from_webkit(text: &str) -> Option<f64> {
    let micros: i64 = text.parse().ok()?;
    (micros > WEBKIT_EPOCH_OFFSET_MICROS)
        .then(|| (micros - WEBKIT_EPOCH_OFFSET_MICROS) as f64 / 1000.0)
}

fn join(tree: &mut Vec<BookmarkNode>, extra: Vec<BookmarkNode>) {
    for folder in extra {
        match tree
            .iter_mut()
            .find(|existing| existing.role == folder.role)
        {
            Some(same) => same
                .children
                .get_or_insert_with(Vec::new)
                .extend(folder.children.unwrap_or_default()),
            None => tree.push(folder),
        }
    }
}

fn roots(
    bytes: &[u8],
    limits: &Limits,
    nodes: &mut usize,
) -> Option<(Vec<BookmarkNode>, Option<Value>)> {
    let mut top = json::parse(bytes, limits.max_json_depth)?;
    let roots = top.as_object_mut()?.get_mut("roots")?.as_object_mut()?;
    let opera = roots.remove(OPERA_FOLDERS);
    Some((folders(roots, &ROOTS, limits, nodes), opera))
}

fn folders(
    from: &Map<String, Value>,
    wanted: &[(&str, &str, &str)],
    limits: &Limits,
    nodes: &mut usize,
) -> Vec<BookmarkNode> {
    let mut folders = Vec::new();
    for &(key, role, default_title) in wanted {
        let Some(json) = from.get(key).and_then(Value::as_object) else {
            continue;
        };
        let Some(mut folder) = node(json, 0, limits, nodes) else {
            continue;
        };
        if folder.children.as_ref().is_none_or(Vec::is_empty) {
            continue;
        }
        folder.role = Some(role.to_owned());
        folder.title = text(json, "name")
            .filter(|name| !name.is_empty())
            .unwrap_or(default_title)
            .to_owned();
        folders.push(folder);
    }
    folders
}

fn node(
    json: &Map<String, Value>,
    depth: usize,
    limits: &Limits,
    nodes: &mut usize,
) -> Option<BookmarkNode> {
    if *nodes >= limits.max_nodes {
        return None;
    }
    let title = text(json, "name").unwrap_or_default();
    let date_added = text(json, "date_added").and_then(from_webkit);
    match text(json, "type") {
        Some("url") => {
            let url = text(json, "url").filter(|url| !url.is_empty())?;
            *nodes += 1;
            Some(BookmarkNode::link(title, url, date_added))
        }
        Some("folder") => {
            *nodes += 1;
            let mut children = Vec::new();
            if depth < limits.max_folder_depth {
                if let Some(list) = json.get("children").and_then(Value::as_array) {
                    for child in list.iter().filter_map(Value::as_object) {
                        if *nodes >= limits.max_nodes {
                            break;
                        }
                        if let Some(made) = node(child, depth + 1, limits, nodes) {
                            if !is_operas_computer_folder(child) || made.link_count() > 0 {
                                children.push(made);
                            }
                        }
                    }
                }
            }
            Some(BookmarkNode::folder(title, children, date_added))
        }
        _ => None,
    }
}

fn is_operas_computer_folder(json: &Map<String, Value>) -> bool {
    let marks = json.get("meta_info").and_then(Value::as_object);
    marks.is_some_and(|marks| marks.contains_key(OPERA_COMPUTER_MARK))
}

fn text<'a>(json: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    json.get(key).and_then(Value::as_str)
}
