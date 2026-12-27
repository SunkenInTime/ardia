use super::*;
use crate::windows::BrowserWindow;
use crate::{DataDir, WindowId};
use std::sync::Arc;
use std::time::Duration;

const HOME: &str = "https://a.test/home";
const ROOM: usize = 4096;

fn work() -> ProfileId {
    ProfileId::new("work")
}

fn state_with(window: &str, profile: &ProfileId, url: &str) -> BrowserState {
    let private = ProfileId::incognito(&WindowId::new("p"), &work());
    let mut state = BrowserState::default();
    for (id, kind, owner) in [
        ("w", WindowKind::Main, work()),
        ("p", WindowKind::Incognito, private.clone()),
        ("mislabelled", WindowKind::Main, private),
    ] {
        let made = BrowserWindow::new(WindowId::new(id), kind, owner, 0);
        Arc::make_mut(&mut state.windows).insert(WindowId::new(id), Arc::new(made));
    }
    let id = TabId::new("t");
    let tab = Tab::new(id.clone(), WindowId::new(window), profile.clone(), url, 0);
    Arc::make_mut(&mut state.tabs).insert(id, Arc::new(tab));
    state
}

fn shown(state: &BrowserState) -> &Tab {
    state.tab("t").expect("an open tab")
}

fn names(folder: &DataDir) -> Vec<String> {
    folder.list("")
}

#[test]
fn private_local_internal_and_flagged_pages_are_never_kept() {
    let regular = work();
    let private = ProfileId::incognito(&WindowId::new("p"), &regular);
    let urls = [
        (HOME, true),
        ("HTTP://a.test/", true),
        ("", false),
        ("file:///Users/me/taxes.pdf", false),
        ("chrome://settings/passwords", false),
        ("ardia://settings", false),
        ("chrome-extension://abc/popup.html", false),
        ("view-source:https://a.test/", false),
        ("data:text/html,hi", false),
        ("blob:https://a.test/1", false),
        ("about:blank", false),
        ("httpsx://a.test/", false),
    ];
    let mut allowed = 0;
    for (url, web) in urls {
        for window in ["w", "p", "mislabelled", "gone"] {
            for profile in [&regular, &private] {
                for trust in [PageTrust::Ordinary, PageTrust::Sensitive] {
                    let state = state_with(window, profile, url);
                    let expected =
                        web && window == "w" && *profile == regular && trust == PageTrust::Ordinary;
                    let case = format!("{url} {window} {profile} {trust:?}");
                    let tab = shown(&state);
                    assert_eq!(may_snapshot(&state, tab, trust), expected, "{case}");
                    let page = SnapshotPage::of(tab);
                    assert_eq!(page.may_be_kept(&state, trust), expected, "{case}");
                    allowed += usize::from(expected);
                }
            }
        }
    }
    assert_eq!(allowed, 2, "both web addresses, once each");
}

#[test]
fn a_page_its_tab_no_longer_shows_may_not_be_kept() {
    let page = SnapshotPage::of(shown(&state_with("w", &work(), HOME)));
    let trust = PageTrust::Ordinary;
    assert!(page.may_be_kept(&state_with("w", &work(), HOME), trust));
    let moved = state_with("w", &work(), "https://a.test/home#part");
    assert!(!page.may_be_kept(&moved, trust), "another address");
    let other = state_with("w", &ProfileId::new("home"), HOME);
    assert!(!page.may_be_kept(&other, trust), "another profile");
    assert!(!page.may_be_kept(&BrowserState::default(), trust), "closed");
    let names = [&moved, &other].map(|state| SnapshotPage::of(shown(state)).file_name());
    assert!(!names.contains(&page.file_name()));
    assert!(!page.file_name().contains("a.test"));
}

#[test]
fn every_cut_and_every_damaged_byte_is_refused() {
    let dir = tempfile::tempdir().expect("a folder");
    let data = DataDir::new(dir.path());
    let folder = data.folder(FOLDER).expect("a name");
    let mut disk = SnapshotFolder::of(&data).expect("a name");
    assert!(disk.write("page", b"a picture"));
    assert_eq!(disk.read("page", ROOM).as_deref(), Some(&b"a picture"[..]));
    let path = folder.path("page").expect("a name");
    let good = std::fs::read(&path).expect("the file");
    assert_eq!(good.len(), HEADER_LEN + b"a picture".len());
    assert!(disk.read("page", good.len()).is_some());
    assert!(disk.read("page", good.len() - 1).is_none(), "over the cap");
    let mut broken: Vec<Vec<u8>> = (0..good.len()).map(|cut| good[..cut].to_vec()).collect();
    for at in 0..good.len() {
        for flip in [1, 0x80, 0xff] {
            let mut bytes = good.clone();
            bytes[at] ^= flip;
            broken.push(bytes);
        }
    }
    broken.push([good.as_slice(), b"x"].concat());
    for bytes in broken {
        std::fs::write(&path, &bytes).expect("a damaged file");
        assert!(disk.read("page", ROOM).is_none(), "{bytes:?}");
    }
    std::fs::write(folder.path("another").expect("a name"), &good).expect("a copy");
    assert!(disk.read("another", ROOM).is_none(), "another page's file");
    assert!(disk.read("missing", ROOM).is_none());
}

#[test]
fn a_sweep_drops_everything_it_was_not_told_to_keep() {
    let dir = tempfile::tempdir().expect("a folder");
    let data = DataDir::new(dir.path());
    let folder = data.folder(FOLDER).expect("a name");
    let mut disk = SnapshotFolder::of(&data).expect("a name");
    assert!(disk.sweep(&[]), "nothing to clear before the first write");
    for name in ["kept", "closed"] {
        assert!(disk.write(name, b"x"));
    }
    std::fs::write(folder.root().join(".kept.1.2.tmp"), b"half").expect("a leftover");
    let stray = folder.root().join("stray-folder");
    std::fs::create_dir(&stray).expect("a folder nobody asked for");
    assert!(
        disk.sweep(&["kept".to_owned()]),
        "a folder is not a leftover"
    );
    assert_eq!(names(&folder), ["kept", "stray-folder"]);
    std::fs::remove_dir(&stray).expect("the folder");
    assert!(disk.remove("kept") && disk.remove("kept"));
    assert!(names(&folder).is_empty());
}

#[cfg(unix)]
#[test]
fn a_sweep_says_when_a_leftover_could_not_be_deleted() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let dir = tempfile::tempdir().expect("a folder");
    let data = DataDir::new(dir.path());
    let folder = data.folder(FOLDER).expect("a name");
    let mut disk = SnapshotFolder::of(&data).expect("a name");
    assert!(disk.write("kept", b"x"));
    std::fs::write(folder.root().join(".kept.1.2.tmp"), b"half").expect("a leftover");
    let mode = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(folder.root(), mode).expect("permissions");
    };
    mode(0o555);
    let refused = disk.sweep(&["kept".to_owned()]);
    mode(0o700);
    assert!(!refused);
    assert!(disk.sweep(&["kept".to_owned()]));
    assert_eq!(names(&folder), ["kept"]);
}

#[test]
fn an_empty_picture_never_replaces_a_readable_one() {
    let dir = tempfile::tempdir().expect("a folder");
    let mut disk = SnapshotFolder::of(&DataDir::new(dir.path())).expect("a name");
    assert!(disk.write("page", b"x"));
    assert!(!disk.write("page", b""));
    assert_eq!(disk.read("page", ROOM).as_deref(), Some(&b"x"[..]));
    assert!(!disk.write("new", b""));
    assert!(disk.read("new", ROOM).is_none());
}

#[test]
fn the_folder_closes_with_the_data_folder_it_belongs_to() {
    let dir = tempfile::tempdir().expect("a folder");
    let data = DataDir::new(dir.path());
    let folder = data.folder(FOLDER).expect("a name");
    let mut disk = SnapshotFolder::of(&data).expect("a name");
    assert!(disk.write("kept", b"x"));
    assert!(data.fence().close(Duration::from_secs(30)));
    assert!(!disk.write("late", b"x"));
    assert!(!disk.sweep(&[]), "the folder is no longer ours to clear");
    assert_eq!(names(&folder), ["kept"]);
    assert!(data.folder("../elsewhere").is_err());
}
