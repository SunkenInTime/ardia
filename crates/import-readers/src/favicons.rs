use std::collections::{HashMap, HashSet};
use std::path::Path;

use base64::Engine;

use super::is_web_url;
use super::sqlite::{Row, Snapshot};

pub const MAXIMUM_PAGES: usize = 1000;
pub const MAXIMUM_PNG_BYTES: usize = 16 * 1024;
pub const MAXIMUM_TOTAL_BYTES: usize = 6 * 1024 * 1024;
const PREFERRED_WIDTH: i64 = 32;
pub const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

pub use super::ImportedFavicon;

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

pub fn origin(page: &str) -> Option<String> {
    let url = url::Url::parse(page).ok()?;
    let host = url.host_str().filter(|h| !h.is_empty())?.to_lowercase();
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

fn without_fragment(page: &str) -> &str {
    page.split('#').next().unwrap_or(page)
}

fn first(page: &str, db: &Snapshot, condition: &str, order: &str) -> Option<ImportedFavicon> {
    let mut result = None;
    let sql = format!(
        "SELECT favicons.url AS icon_url, favicon_bitmaps.image_data AS png FROM icon_mapping \
         JOIN favicons ON favicons.id = icon_mapping.icon_id \
         JOIN favicon_bitmaps ON favicon_bitmaps.icon_id = favicons.id \
         WHERE {condition} AND favicons.icon_type = 1 \
         AND length(favicon_bitmaps.image_data) BETWEEN 1 AND {MAXIMUM_PNG_BYTES} \
         ORDER BY {order} CASE WHEN favicon_bitmaps.width >= {PREFERRED_WIDTH} THEN favicon_bitmaps.width \
         ELSE 1000000 - favicon_bitmaps.width END"
    );
    let _ = db.query(&sql, |row: &Row<'_>| {
        let (Some(icon), Some(png)) = (row.text("icon_url"), row.blob("png")) else {
            return true;
        };
        if !png.starts_with(&PNG_SIGNATURE) {
            return true;
        }
        result = Some(ImportedFavicon {
            page: page.to_owned(),
            icon,
            png: b64(&png),
        });
        false
    });
    result
}

fn look_up(page: &str, db: &Snapshot) -> Option<ImportedFavicon> {
    let bare = without_fragment(page);
    let exact: Vec<&str> = if bare == page {
        vec![page]
    } else {
        vec![page, bare]
    };
    for url in exact {
        if let Some(icon) = first(
            page,
            db,
            &format!("icon_mapping.page_url = {}", quote(url)),
            "",
        ) {
            return Some(icon);
        }
    }
    let origin = origin(page)?;
    first(
        page,
        db,
        &format!(
            "icon_mapping.page_url >= {} AND icon_mapping.page_url < {}",
            quote(&format!("{origin}/")),
            quote(&format!("{origin}0"))
        ),
        &format!(
            "icon_mapping.page_url = {} DESC, icon_mapping.id DESC,",
            quote(&format!("{origin}/"))
        ),
    )
}

pub fn chromium(profiles: &[&Path], pages: &[String]) -> Vec<ImportedFavicon> {
    let mut wanted: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    for page in pages {
        if is_web_url(page) && seen.insert(page.as_str()) {
            wanted.push(page);
            if wanted.len() == MAXIMUM_PAGES {
                break;
            }
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found: HashMap<&str, ImportedFavicon> = HashMap::new();
    let mut total = 0;
    for profile in profiles {
        let missing: Vec<&str> = wanted
            .iter()
            .copied()
            .filter(|p| !found.contains_key(p))
            .collect();
        if missing.is_empty() || total >= MAXIMUM_TOTAL_BYTES {
            break;
        }
        let Ok(db) = Snapshot::copying(&profile.join("Favicons")) else {
            continue;
        };
        if !db.table_exists("icon_mapping") {
            continue;
        }
        for page in missing {
            let Some(icon) = look_up(page, &db) else {
                continue;
            };
            total += icon.png.len();
            if total > MAXIMUM_TOTAL_BYTES {
                break;
            }
            found.insert(page, icon);
        }
    }
    wanted.iter().filter_map(|p| found.remove(p)).collect()
}

pub fn preferring(
    cached: Vec<ImportedFavicon>,
    known: Vec<ImportedFavicon>,
) -> Vec<ImportedFavicon> {
    let taken: HashSet<String> = cached.iter().map(|f| f.page.clone()).collect();
    let mut total: usize = cached.iter().map(|f| f.png.len()).sum();
    let mut out = cached;
    for icon in known {
        if taken.contains(&icon.page) || total + icon.png.len() > MAXIMUM_TOTAL_BYTES {
            continue;
        }
        total += icon.png.len();
        out.push(icon);
    }
    out
}

pub fn session_icons(icons: &[ImportedFavicon], pages: &[String]) -> Vec<ImportedFavicon> {
    let wanted: HashSet<&str> = pages.iter().map(|p| without_fragment(p)).collect();
    let mut seen = HashSet::new();
    let mut total = 0;
    let mut out = Vec::new();
    for icon in icons {
        let key = without_fragment(&icon.page);
        if !wanted.contains(key) || !seen.insert(key.to_owned()) {
            continue;
        }
        if out.len() >= MAXIMUM_PAGES {
            break;
        }
        if total + icon.png.len() > MAXIMUM_TOTAL_BYTES {
            continue;
        }
        total += icon.png.len();
        out.push(icon.clone());
    }
    out
}

pub mod firefox {
    use super::*;

    const LARGEST_SIDE: usize = 64;
    const PNG_HEADER_BYTES: usize = 24;
    const CANDIDATES_PER_SOURCE: usize = 32;
    const RECENT_PAGES_PER_SITE: usize = 8;
    const MAXIMUM_ROOT_ICONS: usize = 50_000;
    const BOUND_PER_QUERY: usize = 200;
    const EXACT_ADDRESSES_PER_PAGE: usize = 16;

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct Origin {
        scheme: String,
        host: String,
        port: Option<u16>,
    }

    impl Origin {
        fn site(&self) -> String {
            match self.port {
                Some(p) => format!("{}://{}:{p}", self.scheme, self.host),
                None => format!("{}://{}", self.scheme, self.host),
            }
        }
        fn home(&self) -> String {
            format!("{}/", self.site())
        }
        fn root_key(&self) -> String {
            let host = self.host.strip_prefix("www.").unwrap_or(&self.host);
            match self.port {
                Some(p) => format!("{host}:{p}"),
                None => host.to_owned(),
            }
        }
        fn reversed_host(&self) -> String {
            let bare = self
                .host
                .strip_prefix('[')
                .and_then(|h| h.strip_suffix(']'))
                .unwrap_or(&self.host);
            format!("{}.", bare.chars().rev().collect::<String>())
        }
    }

    struct Parts {
        origin: Origin,
        has_user: bool,
        path: String,
        has_query: bool,
        has_fragment: bool,
    }

    fn parts(url: &str) -> Option<Parts> {
        let (scheme, rest) = url.split_once("://")?;
        let scheme = scheme.to_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_end];
        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        let (host, port): (&str, Option<&str>) = if host_port.starts_with('[') {
            let close = host_port.find(']')?;
            let address = &host_port[1..close];
            if address.is_empty()
                || !address
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
            {
                return None;
            }
            let after = &host_port[close + 1..];
            if !(after.is_empty() || after.starts_with(':')) {
                return None;
            }
            (
                &host_port[..=close],
                (!after.is_empty()).then(|| &after[1..]),
            )
        } else if let Some(colon) = host_port.rfind(':') {
            (&host_port[..colon], Some(&host_port[colon + 1..]))
        } else {
            (host_port, None)
        };
        if host.is_empty()
            || !(host.starts_with('[')
                || host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)))
        {
            return None;
        }
        let mut number = None;
        if let Some(port) = port {
            if !(1..=5).contains(&port.len()) || !port.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let value: u32 = port.parse().ok()?;
            if !(1..=65535).contains(&value) {
                return None;
            }
            let default = if scheme == "https" { 443 } else { 80 };
            number = (value != default).then_some(value as u16);
        }
        let tail = &rest[authority_end..];
        let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
        Some(Parts {
            origin: Origin {
                scheme,
                host: host.to_lowercase(),
                port: number,
            },
            has_user: authority.contains('@'),
            path: tail[..path_end].to_owned(),
            has_query: tail[path_end..].starts_with('?'),
            has_fragment: tail.contains('#'),
        })
    }

    pub fn origin(url: &str) -> Option<Origin> {
        parts(url).map(|p| p.origin)
    }

    pub fn root_icon_key(url: &str) -> Option<String> {
        let p = parts(url)?;
        (!p.has_user && p.path == "/favicon.ico" && !p.has_query && !p.has_fragment)
            .then(|| p.origin.root_key())
    }

    fn word(bytes: &[u8], at: usize) -> usize {
        bytes[at..at + 4]
            .iter()
            .fold(0usize, |acc, b| (acc << 8) | *b as usize)
    }

    pub fn png_size(bytes: &[u8]) -> Option<(usize, usize)> {
        if bytes.len() < PNG_HEADER_BYTES
            || !bytes.starts_with(&PNG_SIGNATURE)
            || bytes[8..16] != [0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52]
        {
            return None;
        }
        let (width, height) = (word(bytes, 16), word(bytes, 20));
        if !(1..=LARGEST_SIDE).contains(&width) || !(1..=LARGEST_SIDE).contains(&height) {
            return None;
        }
        let mut at = 8;
        let mut saw_data = false;
        while at + 12 <= bytes.len() {
            let length = word(bytes, at);
            let kind = &bytes[at + 4..at + 8];
            if length > bytes.len() - at - 12 {
                return None;
            }
            let end = at + 12 + length;
            if at == 8 {
                if kind != b"IHDR" || length != 13 {
                    return None;
                }
            } else if kind == b"IHDR" {
                return None;
            } else if kind == b"IDAT" {
                saw_data = saw_data || length > 0;
            } else if kind == b"IEND" {
                return (length == 0 && end == bytes.len() && saw_data).then_some((width, height));
            }
            at = end;
        }
        None
    }

    fn key(page: &str) -> String {
        without_fragment(page).to_owned()
    }

    #[derive(Clone, PartialEq, Eq, Hash)]
    enum Source {
        Page(i64),
        Icons(Vec<i64>),
    }

    #[derive(Clone)]
    struct Icon {
        url: String,
        png: String,
    }

    fn best(db: &Snapshot, source: &Source) -> Option<Icon> {
        let filter = match source {
            Source::Page(id) => {
                format!("id IN (SELECT icon_id FROM moz_icons_to_pages WHERE page_id = {id})")
            }
            Source::Icons(ids) => format!(
                "id IN ({})",
                ids.iter()
                    .map(i64::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        let mut picked: Option<(Icon, usize, usize)> = None;
        let _ = db.query(
            &format!(
                "SELECT icon_url, data FROM moz_icons WHERE {filter} AND typeof(data) = 'blob' \
                 AND length(data) BETWEEN {PNG_HEADER_BYTES} AND {MAXIMUM_PNG_BYTES} ORDER BY id LIMIT {CANDIDATES_PER_SOURCE}"
            ),
            |row| {
                let (Some(url), Some(data)) = (row.text("icon_url"), row.blob("data")) else {
                    return true;
                };
                let Some((w, h)) = png_size(&data) else {
                    return true;
                };
                if picked
                    .as_ref()
                    .is_none_or(|(_, pw, ph)| w > *pw || (w == *pw && h > *ph))
                {
                    picked = Some((Icon { url, png: b64(&data) }, w, h));
                }
                true
            },
        );
        picked.map(|(icon, _, _)| icon)
    }

    fn page_ids(db: &Snapshot, urls: &[String]) -> HashMap<String, i64> {
        let mut ids = HashMap::new();
        for chunk in urls.chunks(BOUND_PER_QUERY) {
            let list = chunk
                .iter()
                .map(|u| quote(u))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = db.query(
                &format!("SELECT id, page_url FROM moz_pages_w_icons WHERE page_url IN ({list})"),
                |row| {
                    if let (Some(url), Some(id)) = (row.text("page_url"), row.int("id")) {
                        ids.insert(url, id);
                    }
                    true
                },
            );
        }
        ids
    }

    fn root_icons(db: &Snapshot, keys: &HashSet<String>) -> HashMap<String, Vec<i64>> {
        let mut roots: HashMap<String, Vec<i64>> = HashMap::new();
        if keys.is_empty() {
            return roots;
        }
        let _ = db.query(
            &format!("SELECT id, icon_url FROM moz_icons WHERE root = 1 ORDER BY id LIMIT {MAXIMUM_ROOT_ICONS}"),
            |row| {
                if let (Some(url), Some(id)) = (row.text("icon_url"), row.int("id"))
                    && let Some(key) = root_icon_key(&url).filter(|k| keys.contains(k))
                {
                    roots.entry(key).or_default().push(id);
                }
                true
            },
        );
        roots
    }

    fn recent_pages(places: &Snapshot, origin: &Origin) -> Vec<String> {
        let mut urls = Vec::new();
        let _ = places.query(
            &format!(
                "SELECT url FROM moz_places WHERE rev_host = {} AND last_visit_date IS NOT NULL \
                 AND url >= {} AND url < {} AND url <> {} ORDER BY last_visit_date DESC LIMIT {RECENT_PAGES_PER_SITE}",
                quote(&origin.reversed_host()),
                quote(&origin.home()),
                quote(&format!("{}0", origin.site())),
                quote(&origin.home())
            ),
            |row| {
                if let Some(url) = row.text("url") {
                    urls.push(url);
                }
                true
            },
        );
        urls
    }

    struct Group {
        key: String,
        pages: Vec<String>,
        origin: Option<Origin>,
    }

    pub fn merged(
        profile: &Path,
        pages: &[String],
        known: Vec<ImportedFavicon>,
    ) -> Vec<ImportedFavicon> {
        let mut out = Vec::new();
        let mut keys = HashSet::new();
        let mut total = 0;
        for icon in known {
            if keys.len() >= MAXIMUM_PAGES || keys.contains(&key(&icon.page)) {
                continue;
            }
            if total + icon.png.len() > MAXIMUM_TOTAL_BYTES {
                continue;
            }
            keys.insert(key(&icon.page));
            total += icon.png.len();
            out.push(icon);
        }
        let mut wanted: Vec<Group> = Vec::new();
        let mut group_at: HashMap<String, usize> = HashMap::new();
        for page in pages
            .iter()
            .filter(|p| is_web_url(p) && !keys.contains(&key(p)))
        {
            if let Some(&at) = group_at.get(&key(page)) {
                if wanted[at].pages.len() < EXACT_ADDRESSES_PER_PAGE
                    && !wanted[at].pages.contains(page)
                {
                    wanted[at].pages.push(page.clone());
                }
                continue;
            }
            if keys.len() + wanted.len() >= MAXIMUM_PAGES {
                continue;
            }
            group_at.insert(key(page), wanted.len());
            wanted.push(Group {
                key: key(page),
                pages: vec![page.clone()],
                origin: origin(page),
            });
        }
        if wanted.is_empty() || total >= MAXIMUM_TOTAL_BYTES {
            return out;
        }
        let Ok(db) = Snapshot::copying(&profile.join("favicons.sqlite")) else {
            return out;
        };
        if !["moz_icons", "moz_pages_w_icons", "moz_icons_to_pages"]
            .iter()
            .all(|t| db.table_exists(t))
        {
            return out;
        }
        let mut chosen: HashMap<Source, Option<Icon>> = HashMap::new();
        let mut choose = |source: Source| -> Option<Icon> {
            chosen
                .entry(source.clone())
                .or_insert_with(|| best(&db, &source))
                .clone()
        };
        let mut urls: HashSet<String> = HashSet::new();
        for g in &wanted {
            urls.extend(g.pages.iter().cloned());
            urls.insert(g.key.clone());
            if let Some(o) = &g.origin {
                urls.insert(o.home());
            }
        }
        let urls: Vec<String> = urls.into_iter().collect();
        let ids = page_ids(&db, &urls);
        let root_keys: HashSet<String> = wanted
            .iter()
            .filter_map(|g| g.origin.as_ref().map(Origin::root_key))
            .collect();
        let roots = root_icons(&db, &root_keys);
        let mut found: HashMap<String, Icon> = HashMap::new();
        for group in &wanted {
            let mut page_list: Vec<i64> = Vec::new();
            for url in group.pages.iter().chain(std::iter::once(&group.key)) {
                if let Some(&id) = ids.get(url)
                    && !page_list.contains(&id)
                {
                    page_list.push(id);
                }
            }
            let mut fallbacks: Vec<Source> = Vec::new();
            if let Some(o) = &group.origin {
                if let Some(root) = roots.get(&o.root_key()) {
                    fallbacks.push(Source::Icons(root.clone()));
                }
                if let Some(&home) = ids.get(&o.home())
                    && !page_list.contains(&home)
                {
                    fallbacks.push(Source::Page(home));
                }
            }
            if let Some(hit) = page_list
                .iter()
                .map(|id| Source::Page(*id))
                .chain(fallbacks)
                .find_map(&mut choose)
            {
                found.insert(group.key.clone(), hit);
            }
        }
        let missing: Vec<(String, Origin)> = wanted
            .iter()
            .filter(|g| !found.contains_key(&g.key))
            .filter_map(|g| g.origin.clone().map(|o| (g.key.clone(), o)))
            .collect();
        if !missing.is_empty()
            && let Ok(places) = Snapshot::copying(&profile.join("places.sqlite"))
            && places.table_exists("moz_places")
        {
            let mut recent: HashMap<Origin, Vec<String>> = HashMap::new();
            for (_, o) in &missing {
                if !recent.contains_key(o) {
                    recent.insert(o.clone(), recent_pages(&places, o));
                }
            }
            let all: Vec<String> = recent
                .values()
                .flatten()
                .cloned()
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let recent_ids = page_ids(&db, &all);
            for (group_key, o) in missing {
                if let Some(hit) = recent
                    .get(&o)
                    .into_iter()
                    .flatten()
                    .filter_map(|u| recent_ids.get(u))
                    .map(|id| Source::Page(*id))
                    .find_map(&mut choose)
                {
                    found.insert(group_key, hit);
                }
            }
        }
        for group in &wanted {
            let Some(icon) = found.get(&group.key) else {
                continue;
            };
            total += icon.png.len();
            if total > MAXIMUM_TOTAL_BYTES {
                break;
            }
            out.push(ImportedFavicon {
                page: group.pages[0].clone(),
                icon: icon.url.clone(),
                png: icon.png.clone(),
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    #[test]
    fn chromium_profiles_bring_the_bitmap_for_each_page() {
        let profile = fixture("home/Library/Application Support/Arc/User Data/Default");
        let pages = [
            "https://calendar.example/".to_owned(),
            "https://blog.example/post#top".to_owned(),
            "https://none.example/".to_owned(),
        ];
        let icons = chromium(&[profile.as_path()], &pages);
        assert_eq!(
            icons.iter().map(|i| i.page.as_str()).collect::<Vec<_>>(),
            vec!["https://calendar.example/", "https://blog.example/post#top"]
        );
        assert!(icons.iter().all(|i| {
            base64::engine::general_purpose::STANDARD
                .decode(&i.png)
                .unwrap()
                .starts_with(&PNG_SIGNATURE)
        }));
    }

    #[test]
    fn firefox_profiles_bring_icons_for_their_pages() {
        let profile =
            fixture("home/Library/Application Support/Firefox/Profiles/abcd1234.default-release");
        let icons = firefox::merged(
            &profile,
            &[
                "https://www.mozilla.example/".to_owned(),
                "https://a.example/".to_owned(),
            ],
            Vec::new(),
        );
        assert!(!icons.is_empty());
        assert!(icons.iter().all(|i| !i.icon.is_empty()));
    }

    #[test]
    fn firefox_root_icons_and_png_sizes_are_checked() {
        assert_eq!(
            firefox::root_icon_key("https://www.example.com/favicon.ico").as_deref(),
            Some("example.com")
        );
        assert!(firefox::root_icon_key("https://example.com/favicon.ico?x").is_none());
        assert!(firefox::root_icon_key("https://u@example.com/favicon.ico").is_none());
        assert_eq!(
            firefox::origin("https://Example.com:443/a"),
            firefox::origin("https://example.com/b")
        );
        assert!(firefox::png_size(b"not a png at all, no").is_none());
    }

    #[test]
    fn session_icons_keep_one_per_page() {
        let icon = |page: &str| ImportedFavicon {
            page: page.into(),
            icon: format!("{page}favicon.ico"),
            png: "AAAA".into(),
        };
        let icons = vec![
            icon("https://a.example/#x"),
            icon("https://a.example/"),
            icon("https://b.example/"),
        ];
        let kept = session_icons(&icons, &["https://a.example/".to_owned()]);
        assert_eq!(kept.len(), 1);
    }
}
