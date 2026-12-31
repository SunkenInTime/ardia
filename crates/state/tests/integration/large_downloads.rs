use state::downloads::{Download, DownloadList};
use state::persistence::DataDir;
use state::persistence::documents::{load_downloads, save_downloads};

const COPIES: &str = "downloads-unreadable-";

fn list_of(rows: usize, row_bytes: usize) -> DownloadList {
    let padding = "x".repeat(row_bytes);
    let mut list = DownloadList::default();
    for n in 0..rows {
        list.upsert(
            serde_json::from_value::<Download>(serde_json::json!({
                "id": format!("00000000-0000-4000-8000-{n:012}"),
                "url": format!("https://example.com/{n}?{padding}"),
                "filename": format!("photo-{n}.jpg"),
                "path": format!("/downloads/photo-{n}.jpg"),
                "state": "finished",
                "startTime": 1_700_000_000_000_u64 + n as u64,
            }))
            .unwrap(),
        );
    }
    list
}

#[test]
fn a_download_history_over_16_mib_is_read_back_and_never_copied_aside() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    let list = list_of(70, 256 * 1024);
    for _ in 0..3 {
        assert!(save_downloads(&dir, &list).unwrap().unwrap() > 16 * 1024 * 1024);
    }
    let (reloaded, refused) = load_downloads(&dir);
    assert_eq!(
        (dir.list(COPIES).len(), reloaded.len(), refused),
        (0, 70, false),
        "copies made, rows read back, rows refused"
    );
}

#[test]
fn an_oversized_history_leaves_the_last_readable_save_intact() {
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    let saved = list_of(1, 128);
    assert!(save_downloads(&dir, &saved).unwrap().is_some());
    let oversized = list_of(256, 256 * 1024);
    assert_eq!(save_downloads(&dir, &oversized).unwrap(), None);
    let (reloaded, refused) = load_downloads(&dir);
    assert!(!refused);
    assert_eq!(reloaded.saved(), saved.saved());
    assert!(dir.list(COPIES).is_empty());
}

#[test]
fn bookmarks_use_the_same_limit_for_loading_checking_and_saving() {
    use state::bookmarks::BookmarkTree;
    use state::persistence::documents::{load_bookmarks, save_bookmarks};

    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::new(folder.path());
    let tree = BookmarkTree::new("default", 0);
    let profile = "x".repeat(17 * 1024 * 1024);
    for _ in 0..2 {
        assert!(save_bookmarks(&dir, [(&profile, &tree)]).unwrap());
    }
    let oversized = "y".repeat(64 * 1024 * 1024);
    assert!(!save_bookmarks(&dir, [(&oversized, &tree)]).unwrap());
    assert!(load_bookmarks(&dir, 0).contains_key(&profile));
    assert!(dir.list("bookmarks-cache-unreadable-").is_empty());
}
