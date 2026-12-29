use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::sqlite::Snapshot;
use super::{HistoryEntry, is_web_url, webkit_to_unix_ms};

pub const CANCELLED: &str = "The import was cancelled";

pub fn read(profile: &Path) -> Result<Vec<HistoryEntry>, String> {
    read_cancellable(profile, &AtomicBool::new(false))
}

pub fn read_cancellable(profile: &Path, cancel: &AtomicBool) -> Result<Vec<HistoryEntry>, String> {
    if cancel.load(Ordering::Acquire) {
        return Err(CANCELLED.into());
    }
    let file = profile.join("History");
    let db = Snapshot::copying_cancellable(&file, cancel)?;
    if !db.table_exists("urls") {
        return Err("History has no urls table".into());
    }
    let sql = "SELECT url, title, visit_count, last_visit_time FROM urls \
               WHERE hidden = 0 AND last_visit_time > 0 AND (url LIKE 'http://%' OR url LIKE 'https://%') \
               ORDER BY last_visit_time DESC";
    let mut out = Vec::new();
    let mut seen = 0usize;
    let mut stopped = false;
    db.query_cancellable(sql, cancel, |row| {
        if seen.is_multiple_of(256) && cancel.load(Ordering::Acquire) {
            stopped = true;
            return false;
        }
        seen += 1;
        if let Some(url) = row.text("url").filter(|u| is_web_url(u)) {
            out.push(HistoryEntry {
                url,
                title: row.text("title").unwrap_or_default(),
                visits: row
                    .int("visit_count")
                    .unwrap_or(1)
                    .clamp(1, i64::from(u32::MAX)) as u32,
                last_visit_ms: row
                    .int("last_visit_time")
                    .and_then(webkit_to_unix_ms)
                    .unwrap_or(0.0),
            });
        }
        true
    })?;
    if stopped {
        return Err(CANCELLED.into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    #[test]
    fn chrome_history_reads_web_pages_newest_first_and_leaves_the_file_alone() {
        let profile = fixture("home/Library/Application Support/Google/Chrome/Default");
        let before = std::fs::read(profile.join("History")).unwrap();
        let entries = read(&profile).unwrap();
        assert!(!entries.is_empty());
        assert!(
            entries
                .iter()
                .all(|e| is_web_url(&e.url) && e.last_visit_ms > 0.0)
        );
        assert!(
            entries
                .windows(2)
                .all(|w| w[0].last_visit_ms >= w[1].last_visit_ms)
        );
        assert_eq!(std::fs::read(profile.join("History")).unwrap(), before);
        assert!(!profile.join("History-journal").exists());
    }

    #[test]
    fn cancelling_stops_history_reading() {
        let profile = fixture("home/Library/Application Support/Google/Chrome/Default");
        let cancel = AtomicBool::new(true);
        assert_eq!(read_cancellable(&profile, &cancel).unwrap_err(), CANCELLED);
    }

    #[test]
    fn a_history_file_linked_out_of_the_profile_is_never_read() {
        let outside = tempfile::tempdir().unwrap();
        let history = outside.path().join("History");
        super::super::sqlite::write_database(
            &history,
            "CREATE TABLE urls(id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, hidden INTEGER, last_visit_time INTEGER);\
             INSERT INTO urls VALUES (1, 'https://secret.example/', 'Secret', 1, 0, 13300000000000000);",
        );
        let profile = tempfile::tempdir().unwrap();
        if !super::super::link_file(&history, &profile.path().join("History")) {
            return;
        }
        assert!(super::super::read_regular(&profile.path().join("History"), 1 << 20).is_err());
        assert!(read(profile.path()).is_err());
        assert_eq!(read(outside.path()).unwrap().len(), 1);
    }

    #[test]
    fn cancelling_mid_history_order_by_interrupts_query_and_allows_subsequent_read() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicUsize;

        let dir = tempfile::tempdir().unwrap();
        let sql = "CREATE TABLE urls(id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, hidden INTEGER, last_visit_time INTEGER);\
                   WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000) \
                   INSERT INTO urls SELECT i, 'https://example.com/' || i, 'Page ' || i, 1, 0, \
                   13300000000000000 + ((i * 2654435761) % 3000) * 1000000 FROM n;";
        super::super::sqlite::write_database(&dir.path().join("History"), sql);

        let hits = Arc::new(AtomicUsize::new(0));
        let hook_hits = Arc::clone(&hits);
        let cancel = AtomicBool::new(false);
        let error = super::super::sqlite::with_progress_hook(
            move |flag| {
                if hook_hits.fetch_add(1, Ordering::Relaxed) >= 1 {
                    flag.store(true, Ordering::Release);
                }
            },
            || read_cancellable(dir.path(), &cancel),
        )
        .unwrap_err();
        assert_eq!(error, CANCELLED);
        assert!(hits.load(Ordering::Relaxed) >= 2);

        let entries = read(dir.path()).unwrap();
        assert_eq!(entries.len(), 3000);
        assert!(
            entries
                .windows(2)
                .all(|w| w[0].last_visit_ms >= w[1].last_visit_ms)
        );
    }
}
