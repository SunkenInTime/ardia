use super::page_use::{UNUSED_PAGE, USED_AS_BOOKMARK, page_score, recency, visit_weight};
use super::{Candidate, Descending, Query, best_by_key, strip_web_scheme};
use super::{MAX_INDEXED_SHOWN, MAX_INDEXED_TITLE};
use crate::Millis;
use crate::safety::{LONGEST_QUERY, clamp_text, clean_label, is_clean_url};
use crate::url::{host_of, strip_trailing_path_slash};
use parking_lot::{Mutex, RwLock};
use rusqlite::{Connection, ErrorCode, Params, Row, ToSql, Transaction, params};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::{cmp::Reverse, fs, io};

pub const DATABASE_FILE: &str = "omnibox-cache.sqlite";
pub const MOST_PAGES: usize = 10_000;
pub const MOST_BOOKMARKS: usize = 5_000;
const TYPED_WORTH: f64 = 2.0;
const SETUP: &str = "PRAGMA busy_timeout = 250; PRAGMA locking_mode = EXCLUSIVE; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA secure_delete = ON";
const SCHEMA: &str = "CREATE TABLE pages (url TEXT PRIMARY KEY NOT NULL, title TEXT NOT NULL, visit_count INTEGER NOT NULL, typed_count INTEGER NOT NULL, last_visit_ms INTEGER NOT NULL, is_bookmark INTEGER NOT NULL, favicon_url TEXT, host TEXT NOT NULL) STRICT, WITHOUT ROWID";
const STAMP: &str = "SELECT user_version || ' ' || coalesce((SELECT group_concat(sql) FROM sqlite_schema), '') FROM pragma_user_version";
const HISTORY: &str = "INSERT INTO pages VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7) ON CONFLICT(url) DO UPDATE SET title = CASE WHEN is_bookmark OR excluded.title = '' THEN title ELSE excluded.title END, visit_count = excluded.visit_count, typed_count = excluded.typed_count, last_visit_ms = excluded.last_visit_ms, favicon_url = coalesce(excluded.favicon_url, favicon_url)";
const REPLACE_HISTORY: &str = "INSERT INTO pages VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6, ?7) ON CONFLICT(url) DO UPDATE SET title = CASE WHEN is_bookmark THEN title ELSE excluded.title END, visit_count = excluded.visit_count, typed_count = excluded.typed_count, last_visit_ms = excluded.last_visit_ms, favicon_url = excluded.favicon_url";
const BOOKMARK: &str = "INSERT INTO pages VALUES (?1, ?2, 0, 0, 0, 1, ?6, ?7) ON CONFLICT(url) DO UPDATE SET title = excluded.title, is_bookmark = 1, favicon_url = coalesce(excluded.favicon_url, favicon_url)";
const UNMARK: &str = "UPDATE pages SET is_bookmark = 0, title = '', favicon_url = NULL WHERE is_bookmark = 1 RETURNING url";
const SWEEP: &str = "DELETE FROM pages WHERE is_bookmark = 0 AND visit_count = 0 RETURNING url";
const EVICT: &str = "DELETE FROM pages WHERE url IN (SELECT url FROM pages WHERE is_bookmark = 0 ORDER BY typed_count > 0 OR visit_count > 2, last_visit_ms, url LIMIT max(0, (SELECT count(*) FROM pages) - ?1)) RETURNING url";
const UNVISIT: &str = "UPDATE pages SET visit_count = 0, typed_count = 0, last_visit_ms = 0, favicon_url = NULL WHERE";
const SINCE: &str = "visit_count > 0 AND (last_visit_ms >= ?1 OR last_visit_ms = 0)";
const TRUNCATE_LOG: &str = "PRAGMA wal_checkpoint(TRUNCATE)";

#[derive(Debug, thiserror::Error)]
pub enum LocalStoreError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("file: {0}")]
    File(#[from] io::Error),
    #[error("the omnibox cache is not one this version wrote")]
    Unusable,
    #[error("refused: {0}")]
    Refused(&'static str),
}

type Result<T> = std::result::Result<T, LocalStoreError>;
type Work<'a> = &'a dyn Fn(&Transaction<'_>) -> Result<Vec<String>>;
type Refreshed = Vec<(String, Option<Indexed>)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browsing {
    Regular,
    Incognito,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalPage {
    pub url: String,
    pub title: String,
    pub visit_count: u32,
    pub typed_count: u32,
    pub last_visit_ms: Millis,
    pub is_bookmark: bool,
    pub favicon_url: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StorablePage(LocalPage);

impl StorablePage {
    pub fn new(browsing: Browsing, page: &LocalPage) -> Option<Self> {
        let kept = (browsing == Browsing::Regular).then_some(page);
        kept.and_then(cleaned).map(Self)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SyncTicket(u64);

fn web_url(text: &str) -> Option<String> {
    let text = Some(text).filter(|text| text.len() <= MAX_INDEXED_SHOWN && is_clean_url(text))?;
    let parsed = url::Url::parse(text).ok()?;
    let plain = matches!(parsed.scheme(), "http" | "https")
        && parsed.username().is_empty()
        && parsed.password().is_none();
    (plain && parsed.as_str().len() <= MAX_INDEXED_SHOWN).then(|| parsed.into())
}

fn cleaned(page: &LocalPage) -> Option<LocalPage> {
    let visit_count = page.visit_count.max(page.typed_count);
    let visited = Millis::from(visit_count > 0);
    Some(LocalPage {
        visit_count,
        url: web_url(&page.url)?,
        title: clean_label(&page.title, MAX_INDEXED_TITLE),
        last_visit_ms: page.last_visit_ms.max(0) * visited,
        favicon_url: page.favicon_url.as_deref().and_then(web_url),
        ..*page
    })
}

fn site_of(url: &str) -> String {
    host_of(url).trim_end_matches('.').to_owned()
}

struct Indexed {
    page: LocalPage,
    shown: Candidate,
}

impl Indexed {
    fn new(page: LocalPage) -> Self {
        let shown = Candidate::new(&page.url, &page.title, None);
        Self { page, shown }
    }

    fn scored(&self, query: &Query, now: Millis) -> Option<(Descending, &LocalPage)> {
        let text = query.score(&self.shown);
        let page = &self.page;
        let opened = visit_weight(page.visit_count) + TYPED_WORTH * visit_weight(page.typed_count);
        let marked = f64::from(u8::from(page.is_bookmark)) * USED_AS_BOOKMARK;
        let used = UNUSED_PAGE + opened * recency(now, page.last_visit_ms) + marked;
        (text > 0.0).then(|| (Descending(page_score(text, used)), page))
    }
}

static STORES: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq)]
enum Change {
    History,
    Bookmarks,
    Deletion,
}

pub struct LocalStore {
    path: PathBuf,
    disk: Mutex<Connection>,
    pages: RwLock<BTreeMap<String, Indexed>>,
    deletions: AtomicU64,
    still_on_disk: AtomicBool,
}

impl LocalStore {
    pub fn open(profile_dir: &Path) -> Result<Self> {
        fs::create_dir_all(profile_dir)?;
        let path = profile_dir.join(DATABASE_FILE);
        let (conn, pages) = match load(&path) {
            Err(error) if is_unusable(&error) => {
                discard(&path)?;
                load(&path)?
            }
            loaded => loaded?,
        };
        Ok(Self {
            path,
            disk: Mutex::new(conn),
            pages: RwLock::new(pages),
            deletions: AtomicU64::new(STORES.fetch_add(1 << 32, Ordering::SeqCst)),
            still_on_disk: AtomicBool::new(false),
        })
    }

    pub fn query_instant(&self, typed: &str, now: Millis, limit: usize) -> Vec<LocalPage> {
        let lower = clamp_text(typed.trim(), LONGEST_QUERY).to_lowercase();
        let tail = strip_web_scheme(&lower).trim_start_matches("www.");
        let query = Query::new(strip_trailing_path_slash(tail));
        let pages = self.pages.read();
        let scored = pages.values().filter_map(|row| row.scored(&query, now));
        let best = best_by_key(scored, limit, |(score, page)| {
            (*score, Reverse(page.last_visit_ms))
        });
        best.into_iter().map(|(_, page)| page.clone()).collect()
    }

    pub fn sync_ticket(&self) -> SyncTicket {
        SyncTicket(self.deletions.load(Ordering::SeqCst))
    }

    pub fn record_history(&self, asked: SyncTicket, history: &[StorablePage]) -> Result<()> {
        self.write(Change::History, &|tx| {
            refuse_if(self.sync_ticket().0 != asked.0, "read before a deletion")?;
            put(tx, HISTORY, history)
        })
    }

    pub fn replace_history(&self, history: &[StorablePage]) -> Result<()> {
        let unvisit = format!("{UNVISIT} url = ?1 RETURNING url");
        self.write(Change::Deletion, &|tx| {
            let mut changed: BTreeMap<_, _> = history.iter().map(|new| (&new.0.url, new)).collect();
            let mut touched = Vec::new();
            for (url, Indexed { page, .. }) in self.pages.read().iter() {
                let new = changed.get(url).map(|new| &new.0);
                if new == Some(page) {
                    changed.remove(url);
                } else if new.is_none() && page.visit_count > 0 {
                    touched.extend(urls(tx, &unvisit, [url])?);
                }
            }
            touched.extend(put(tx, REPLACE_HISTORY, changed.into_values())?);
            Ok(touched)
        })
    }

    pub fn replace_bookmarks(&self, bookmarks: &[StorablePage]) -> Result<()> {
        refuse_if(bookmarks.len() > MOST_BOOKMARKS, "too many bookmarks")?;
        self.write(Change::Bookmarks, &|tx| {
            let mut touched = urls(tx, UNMARK, [])?;
            touched.extend(put(tx, BOOKMARK, bookmarks)?);
            Ok(touched)
        })
    }

    pub fn delete_url(&self, url: &str) -> Result<()> {
        web_url(url).map_or(Ok(()), |url| self.forget("url = ?1", url))
    }

    pub fn delete_host(&self, host: &str) -> Result<()> {
        let url = web_url(&format!("https://{host}/"));
        let url = url.ok_or(LocalStoreError::Refused("not a host name"))?;
        self.forget("host = ?1", site_of(&url))
    }

    pub fn delete_since(&self, from: Millis) -> Result<()> {
        self.forget(SINCE, from)
    }

    pub fn clear_all(&self) -> Result<()> {
        let clear = "DELETE FROM pages RETURNING url";
        self.write(Change::Deletion, &|tx| urls(tx, clear, []))
    }

    fn forget(&self, which: &str, value: impl ToSql) -> Result<()> {
        let unvisit = format!("{UNVISIT} {which} RETURNING url");
        self.write(Change::Deletion, &|tx| urls(tx, &unvisit, [&value]))
    }

    fn write(&self, change: Change, work: Work<'_>) -> Result<()> {
        let mut disk = self.disk.lock();
        let ready = self.discard_refused();
        let written = ready.and_then(|()| commit(&mut disk, change, work));
        if change == Change::Deletion {
            self.deletions.fetch_add(1, Ordering::SeqCst);
        }
        if change != Change::History && written.is_err() {
            self.pages.write().clear();
            self.still_on_disk.store(true, Ordering::SeqCst);
            *disk = load(Path::new(":memory:"))?.0;
            self.discard_refused()?;
        }
        let rows = written?;
        let mut pages = self.pages.write();
        for (url, row) in rows {
            pages.remove(&url);
            pages.extend(row.map(|row| (url, row)));
        }
        Ok(())
    }

    fn discard_refused(&self) -> Result<()> {
        if self.still_on_disk.load(Ordering::SeqCst) {
            discard(&self.path)?;
            self.still_on_disk.store(false, Ordering::SeqCst);
        }
        Ok(())
    }
}

fn refuse_if(refused: bool, why: &'static str) -> Result<()> {
    let refusal = LocalStoreError::Refused(why);
    (!refused).then_some(()).ok_or(refusal)
}

fn commit(conn: &mut Connection, change: Change, work: Work<'_>) -> Result<Refreshed> {
    let tx = conn.transaction()?;
    let mut touched = work(&tx)?;
    touched.extend(urls(&tx, SWEEP, [])?);
    touched.extend(urls(&tx, EVICT, [MOST_PAGES as i64])?);
    let mut rows = Vec::with_capacity(touched.len());
    let mut select = tx.prepare_cached("SELECT * FROM pages WHERE url = ?1")?;
    for url in touched {
        let page = select.query_and_then([&url], page_of)?.next().transpose()?;
        rows.push((url, page.map(Indexed::new)));
    }
    drop(select);
    tx.commit()?;
    let in_use = change != Change::History && conn.query_row(TRUNCATE_LOG, [], |row| row.get(0))?;
    refuse_if(in_use, "the log is still in use")?;
    Ok(rows)
}

fn put<'a>(
    tx: &Transaction<'_>,
    sql: &str,
    pages: impl IntoIterator<Item = &'a StorablePage>,
) -> Result<Vec<String>> {
    let mut insert = tx.prepare_cached(sql)?;
    let pages = pages.into_iter();
    let mut touched = Vec::with_capacity(pages.size_hint().0);
    for StorablePage(page) in pages {
        insert.execute(params![
            page.url,
            page.title,
            page.visit_count,
            page.typed_count,
            page.last_visit_ms,
            page.favicon_url,
            site_of(&page.url)
        ])?;
        touched.push(page.url.clone());
    }
    Ok(touched)
}

fn urls(tx: &Transaction<'_>, sql: &str, values: impl Params) -> Result<Vec<String>> {
    let mut statement = tx.prepare_cached(sql)?;
    let rows = statement.query_map(values, |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn page_of(row: &Row<'_>) -> Result<LocalPage> {
    let page = LocalPage {
        url: row.get(0)?,
        title: row.get(1)?,
        visit_count: row.get(2)?,
        typed_count: row.get(3)?,
        last_visit_ms: row.get(4)?,
        is_bookmark: row.get(5)?,
        favicon_url: row.get(6)?,
    };
    let raw: (i64, String) = (row.get(5)?, row.get(7)?);
    let same = raw == (page.is_bookmark.into(), site_of(&page.url));
    let ours = same && cleaned(&page).as_ref() == Some(&page);
    ours.then_some(page).ok_or(LocalStoreError::Unusable)
}

fn load(path: &Path) -> Result<(Connection, BTreeMap<String, Indexed>)> {
    let mut conn = Connection::open(path)?;
    conn.execute_batch(SETUP)?;
    let tx = conn.transaction()?;
    let stamp: String = tx.query_row(STAMP, [], |row| row.get(0))?;
    if stamp == "0 " {
        tx.execute_batch(&format!("{SCHEMA}; PRAGMA user_version = 1"))?;
    } else if stamp != format!("1 {SCHEMA}") {
        return Err(LocalStoreError::Unusable);
    }
    urls(&tx, EVICT, [MOST_PAGES as i64])?;
    let mut select = tx.prepare("SELECT * FROM pages")?;
    let kept = select.query_and_then([], page_of)?.take(MOST_PAGES);
    let kept = kept.map(|page| page.map(|page| (page.url.clone(), Indexed::new(page))));
    let pages = kept.collect::<Result<_>>()?;
    drop(select);
    tx.commit()?;
    Ok((conn, pages))
}

fn is_unusable(error: &LocalStoreError) -> bool {
    let LocalStoreError::Sqlite(error) = error else {
        return matches!(error, LocalStoreError::Unusable);
    };
    let code = error.sqlite_error_code();
    code.is_none_or(|code| matches!(code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase))
}

fn discard(path: &Path) -> Result<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        fs::exists(&file)?
            .then(|| fs::remove_file(file))
            .transpose()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
