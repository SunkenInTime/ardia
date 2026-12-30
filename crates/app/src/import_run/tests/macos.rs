use crate::import_readers::fixture;
use crate::import_run::read::patience::{Hand, Patience};
use crate::import_run::read::read_parts;
use crate::import_run::tests::patience::{
    case, copied_home, each_part_fails_alone, read_by_hand, read_only_in_timed_parts,
};
use crate::import_run::tests::{apply, coordinator};
use crate::import_run::*;
use std::sync::atomic::{AtomicBool, Ordering};
use ui::host_data::{ImportBrowserProfile, ImportPlan};

#[test]
fn the_safari_export_brings_bookmarks_history_and_passwords() {
    let plan = ImportPlan {
        source_id: SAFARI_EXPORT.into(),
        source_name: "Safari".into(),
        profiles: Vec::new(),
        kinds: vec!["bookmarks".into(), "history".into(), "passwords".into()],
        target: None,
        file: Some(fixture("safari/Safari Export.zip").display().to_string()),
        ..Default::default()
    };
    let read = read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
    assert!(read[0].bookmarks.as_ref().is_some_and(Result::is_ok));
    assert!(
        read[0]
            .history
            .as_ref()
            .is_some_and(|h| h.as_ref().is_ok_and(|h| !h.is_empty()))
    );
    assert!(
        read[0]
            .passwords
            .as_ref()
            .is_some_and(|p| p.as_ref().is_ok_and(|p| p.len() == 2))
    );
    let app = coordinator(|_| {});
    apply(&app, plan, read);
    assert_eq!(
        app.import_progress().unwrap().notes,
        ["Ardia skipped 1 login missing a website or password."]
    );
}

#[test]
fn a_safari_export_says_which_of_its_files_couldnt_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let bookmarks = b"<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p><DT><A HREF=\"https://a.example/\">A</A></DL><p>";
    let files =
        ["Bookmarks.html", "History.json", "Passwords.csv"].map(|name| dir.path().join(name));
    std::fs::write(&files[0], bookmarks).unwrap();
    std::fs::write(&files[1], r#"{"history":[]}"#).unwrap();
    std::fs::write(&files[2], "Title,URL,Username,Password,Notes,OTPAuth\n").unwrap();
    let plan = ImportPlan {
        source_id: SAFARI_EXPORT.into(),
        source_name: "Safari".into(),
        kinds: vec!["bookmarks".into(), "history".into(), "passwords".into()],
        file: Some(dir.path().display().to_string()),
        ..Default::default()
    };
    let notes = || {
        let read = read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
        (
            read[0].notes.join(" "),
            read[0].bookmarks.as_ref().is_some_and(Result::is_ok),
        )
    };
    assert_eq!(notes(), (String::new(), true));
    let lock = |file: &std::path::Path| {
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o000)).unwrap();
    };
    lock(&files[2]);
    let (note, bookmarks_read) = notes();
    assert!(bookmarks_read && note.starts_with("Some of the Safari export wasn't imported."));
    assert!(note.contains("Couldn't read Passwords.csv: ") && !note.contains("more problem"));
    lock(&files[1]);
    assert!(notes().0.contains("(and 1 more problem)"));
    lock(&files[0]);
    std::fs::write(
        dir.path().join("Passwords 2.csv"),
        "Title,URL,Username,Password,Notes,OTPAuth\n",
    )
    .unwrap();
    let (note, bookmarks_read) = notes();
    assert!(
        !bookmarks_read && !note.contains("Bookmarks.html"),
        "bookmarks fail by themselves"
    );
}

const BOOKMARKS_PAGE: &str =
    "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p><DT><A HREF=\"https://a.example/\">A</A></DL><p>";
const CUT_OFF_PAGE: &str = "<html><body>cut off";

fn read_safari_export(
    files: &[(&str, &str)],
    locked: &[&str],
    kinds: &[&str],
) -> Result<Vec<ReadProfile>, String> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let file = dir.path().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mode = |name: &&str, mode| {
        let permissions = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(dir.path().join(name), permissions).unwrap();
    };
    locked.iter().for_each(|name| mode(name, 0o000));
    let plan = ImportPlan {
        source_id: SAFARI_EXPORT.into(),
        source_name: "Safari".into(),
        kinds: kinds.iter().map(|kind| kind.to_string()).collect(),
        file: Some(dir.path().display().to_string()),
        ..Default::default()
    };
    let read = read_plan(&plan, None, &AtomicBool::new(false));
    locked.iter().for_each(|name| mode(name, 0o755));
    read
}

#[test]
fn a_safari_export_counts_skipped_logins_across_files_only_when_importing_passwords() {
    let files = [
        ("Passwords.csv", "URL,Password\nhttps://a.example/,\n,\n"),
        ("Work/Passwords.csv", "URL,Password\n,pw\n"),
        ("Bookmarks.html", BOOKMARKS_PAGE),
        ("History.json", "{"),
    ];
    let read = read_safari_export(&files, &[], &["passwords", "history"]).unwrap();
    assert_eq!(
        read[0].notes,
        [
            "Some of the Safari export wasn't imported. Couldn't read History.json.",
            "Ardia skipped 2 logins missing a website or password.",
        ]
    );
    let read = read_safari_export(&files[..3], &[], &["bookmarks"]).unwrap();
    assert!(read[0].notes.is_empty());
}

#[test]
fn a_safari_export_with_nothing_to_import_names_one_problem_and_counts_the_rest() {
    use crate::import_readers::safari::NOT_AN_EXPORT;
    let [a, b] = ["Bookmarks-A.html", "Bookmarks-B.html"];
    let fails = |files: &[(&str, &str)], locked: &[&str], kinds: &[&str]| {
        read_safari_export(files, locked, kinds).err().unwrap()
    };
    let all = ["bookmarks", "passwords"];
    let without = &all[1..];

    let cut_off = [("Bookmarks.html", CUT_OFF_PAGE)];
    assert_eq!(
        fails(&cut_off, &[], &all),
        "Couldn't read Bookmarks.html: it isn't a bookmarks file"
    );
    assert_eq!(fails(&cut_off, &[], without), NOT_AN_EXPORT);

    let two = [(a, BOOKMARKS_PAGE), (b, BOOKMARKS_PAGE)];
    let both = fails(&two, &[a, b], &all);
    assert_ne!(both.contains(a), both.contains(b), "{both}");
    assert!(both.ends_with(" (and 1 more problem)"), "{both}");
    assert_eq!(fails(&two, &[a, b], without), NOT_AN_EXPORT);

    let mixed = [
        ("Bookmarks.html", CUT_OFF_PAGE),
        ("History.json", "{\"history\":["),
        ("Passwords.csv", "Title,URL\n"),
        ("Work/History.json", "{}"),
    ];
    let locked = ["Passwords.csv", "Work"];
    let every = fails(&mixed, &locked, &all);
    assert!(
        every.starts_with("Couldn't read Bookmarks.html: "),
        "{every}"
    );
    assert!(every.ends_with(" (and 3 more problems)"), "{every}");
    let others = fails(&mixed, &locked, without);
    assert!(others.starts_with("Couldn't read History.json"), "{others}");
    assert!(others.ends_with(" (and 2 more problems)"), "{others}");

    assert_eq!(fails(&[("Notes.txt", "mine")], &[], &all), NOT_AN_EXPORT);
}

#[test]
fn every_unread_part_of_a_safari_export_counts_once() {
    let (bookmarks, cut_off) = (BOOKMARKS_PAGE, CUT_OFF_PAGE);
    let export = |files: &[(&str, &str)], locked: &[&str], kinds: &[&str]| {
        let mut read = read_safari_export(files, locked, kinds).unwrap();
        let failed = read[0].bookmarks.take().and_then(Result::err);
        (failed.unwrap_or_default(), read[0].notes.join(" "))
    };
    let passwords = (
        "Passwords.csv",
        "Title,URL,Username,Password,Notes,OTPAuth\n",
    );
    let all = ["bookmarks", "passwords"];

    let two = [
        ("Bookmarks-A.html", bookmarks),
        ("Bookmarks-B.html", bookmarks),
        passwords,
    ];
    let both = ["Bookmarks-A.html", "Bookmarks-B.html"];
    let (failed, note) = export(&two, &both, &all);
    for name in both {
        let named = [&failed, &note].map(|text| text.matches(name).count());
        assert_eq!(named.iter().sum::<usize>(), 1, "{name}: {failed} / {note}");
    }
    assert!(
        !failed.is_empty() && !note.contains("more problem"),
        "{note}"
    );
    assert_eq!(export(&two, &both, &all[1..]), Default::default());

    let same = [
        ("Work/Bookmarks.html", bookmarks),
        ("Other/Bookmarks.html/History.json", "{}"),
        passwords,
    ];
    let same_name = ["Work/Bookmarks.html", "Other/Bookmarks.html"];
    for (kinds, fails) in [(&all[..], true), (&all[1..], false)] {
        let (failed, note) = export(&same, &same_name, kinds);
        assert_eq!(failed.contains("Couldn't read Bookmarks.html: "), fails);
        assert!(note.contains("Couldn't read Bookmarks.html: "), "{note}");
        assert!(!note.contains("more problem"), "{note}");
    }

    let broken = [
        ("Bookmarks-A.html", cut_off),
        ("Bookmarks-B.html", cut_off),
        passwords,
    ];
    let (failed, note) = export(&broken, &[], &all);
    assert!(failed.contains("Bookmarks-A.html"), "{failed}");
    assert!(note.contains("Bookmarks-B.html") && !note.contains("Bookmarks-A.html"));
    let beside = [
        broken[0],
        broken[1],
        ("Bookmarks-C.html", bookmarks),
        passwords,
    ];
    let (failed, note) = export(&beside, &[], &all);
    assert_eq!(failed, "");
    assert!(note.contains("Bookmarks-A.html") && note.contains("(and 1 more problem)"));
}

#[test]
fn safari_direct_reads_the_library_folder() {
    let plan = ImportPlan {
        source_id: SAFARI.into(),
        source_name: "Safari".into(),
        kinds: vec!["bookmarks".into(), "history".into()],
        ..ImportPlan::default()
    };
    let read = read_plan(&plan, Some(&fixture("home")), &AtomicBool::new(false)).unwrap();
    assert!(read[0].bookmarks.as_ref().is_some_and(Result::is_ok));
    assert!(read[0].history.as_ref().is_some_and(Result::is_ok));
    let missing = read_plan(&plan, Some(&fixture("nowhere")), &AtomicBool::new(false));
    assert_eq!(
        missing.err().as_deref(),
        Some(crate::import_readers::safari::FULL_DISK_ACCESS_NEEDED)
    );
}

#[test]
fn firefox_and_zen_profiles_read_like_the_old_importer() {
    let root = fixture("home/Library/Application Support/Firefox");
    let firefox = crate::import::definition("firefox").unwrap();
    let profiles = crate::import::firefox_profiles(firefox, &root);
    let default = profiles.iter().find(|p| p.is_default).unwrap().clone();
    let plan = ImportPlan {
        source_id: "firefox".into(),
        source_name: "Firefox".into(),
        profiles: vec![default],
        kinds: ["bookmarks", "history", "tabs", "passwords", "cookies"]
            .iter()
            .map(|k| (*k).to_owned())
            .collect(),
        ..Default::default()
    };
    assert!(needs_unlock(&plan));
    let read = read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
    assert_eq!(
        read[0]
            .bookmarks
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .link_count(),
        4
    );
    assert_eq!(read[0].history.as_ref().unwrap().as_ref().unwrap().len(), 4);
    assert_eq!(read[0].tabs.as_ref().unwrap().as_ref().unwrap().len(), 3);
    assert_eq!(
        read[0].passwords.as_ref().unwrap().as_ref().unwrap().len(),
        2
    );
    assert_eq!(read[0].cookies.as_ref().unwrap().as_ref().unwrap().len(), 6);

    let zen_root = fixture("home/Library/Application Support/zen");
    let zen = crate::import::definition("zen").unwrap();
    let zen_profiles = crate::import::firefox_profiles(zen, &zen_root);
    let main = zen_profiles.iter().find(|p| p.is_default).unwrap().clone();
    assert_eq!(main.spaces.len(), 2);
    let plan = ImportPlan {
        source_id: "zen".into(),
        source_name: "Zen".into(),
        profiles: vec![main],
        kinds: vec![
            "tabs".into(),
            "spaces".into(),
            "pinnedTabs".into(),
            "favorites".into(),
        ],
        ..Default::default()
    };
    let read = read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
    assert_eq!(read[0].spaces.as_ref().unwrap().as_ref().unwrap().len(), 2);
    assert!(read[0].favorites.is_some());
}

fn dia_plan(kinds: &[&str], without_key: bool) -> ImportPlan {
    ImportPlan {
        source_id: "dia".into(),
        source_name: "Dia".into(),
        profiles: vec![ImportBrowserProfile {
            id: "Default".into(),
            name: "Personal".into(),
            path: fixture("home/Library/Application Support/Dia/User Data/Default")
                .display()
                .to_string(),
            is_default: true,
            dia_sidebar: true,
            tabs_need_key: true,
            ..Default::default()
        }],
        kinds: kinds.iter().map(|k| (*k).to_owned()).collect(),
        without_key,
        ..Default::default()
    }
}

#[test]
fn dia_reads_its_sidebar_file_with_the_key_and_asks_dia_without_it() {
    use std::sync::atomic::AtomicUsize;
    let asked = AtomicUsize::new(0);
    let reader = || {
        asked.fetch_add(1, Ordering::SeqCst);
        Some(Ok(crate::import_readers::dia_tabs::DiaTabsResult::default()))
    };
    let key = crate::import_readers::chromium_secrets::derive_key(b"ardia-fixture-secret");
    let plan = dia_plan(&["tabs", "pinnedTabs", "favorites"], false);
    let read = read_plan_reading(
        &plan,
        None,
        &AtomicBool::new(false),
        Some(key),
        true,
        &reader,
    )
    .unwrap();
    let (spaces, primary) = read[0]
        .dia_spaces
        .clone()
        .expect("the sidebar file was read");
    assert!(!spaces.is_empty());
    assert_eq!(primary.as_deref(), Some("space-home"));
    assert!(read[0].dia.file && !read[0].dia.apple_script);
    assert_eq!(
        asked.load(Ordering::SeqCst),
        0,
        "Dia isn't asked when its file reads"
    );

    let skipped = dia_plan(&["tabs", "pinnedTabs", "favorites"], true);
    let read =
        read_plan_reading(&skipped, None, &AtomicBool::new(false), None, true, &reader).unwrap();
    assert!(read[0].dia_spaces.is_none());
    assert!(read[0].dia.apple_script);
    assert!(read[0].refused.contains(&"favorites"));
    assert!(read[0].notes.iter().any(|n| n == FAVORITES_LOCKED));
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    let wrong = crate::import_readers::chromium_secrets::derive_key(b"nope");
    let read = read_plan_reading(
        &plan,
        None,
        &AtomicBool::new(false),
        Some(wrong),
        true,
        &reader,
    )
    .unwrap();
    assert!(read[0].dia.unreadable && read[0].dia.apple_script);
    assert!(read[0].notes.iter().any(|n| n == SIDEBAR_UNREAD));
}

#[test]
fn dia_sidebar_spaces_become_profiles_with_nested_groups() {
    let key = crate::import_readers::chromium_secrets::derive_key(b"ardia-fixture-secret");
    let plan = dia_plan(&["tabs", "pinnedTabs", "favorites"], false);
    let read = read_plan_reading(
        &plan,
        None,
        &AtomicBool::new(false),
        Some(key),
        true,
        &|| None,
    )
    .unwrap();
    let app = coordinator(|_| {});
    apply(&app, plan, read);
    let state = app.store().snapshot();
    let research = state
        .groups
        .values()
        .find(|g| g.name == "Research")
        .expect("Dia's open group");
    let sources = state
        .groups
        .values()
        .find(|g| g.name == "Sources")
        .expect("its nested folder");
    assert_eq!(sources.parent_id.as_ref(), Some(&research.id));
    assert!(!research.pinned);
}

#[test]
fn zen_container_spaces_get_their_own_data_profile() {
    let root = fixture("home/Library/Application Support/zen");
    let zen = crate::import::definition("zen").unwrap();
    let boxes = crate::import::firefox_profiles(zen, &root)
        .into_iter()
        .find(|p| p.id.contains("Containers"))
        .unwrap();
    let plan = ImportPlan {
        source_id: "zen".into(),
        source_name: "Zen".into(),
        profiles: vec![boxes],
        kinds: vec![
            "tabs".into(),
            "spaces".into(),
            "pinnedTabs".into(),
            "favorites".into(),
        ],
        ..Default::default()
    };
    let read = read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
    let app = coordinator(|_| {});
    apply(&app, plan, read);
    let state = app.store().snapshot();
    assert_eq!(state.profile_order.len(), 4);
    let sharing = state
        .profile_order
        .iter()
        .filter_map(|id| state.profile(id.as_str()))
        .filter(|p| p.data_id.is_some())
        .count();
    assert_eq!(
        sharing, 1,
        "only Side shares Home's data; the container spaces keep their own"
    );
}

#[test]
fn safari_without_a_bookmarks_file_skips_bookmarks_and_a_corrupt_one_fails() {
    let home = tempfile::tempdir().unwrap();
    let safari = home.path().join("Library/Safari");
    std::fs::create_dir_all(&safari).unwrap();
    std::fs::copy(
        fixture("home/Library/Safari/History.db"),
        safari.join("History.db"),
    )
    .unwrap();
    let plan = ImportPlan {
        source_id: SAFARI.into(),
        source_name: "Safari".into(),
        kinds: vec!["bookmarks".into(), "history".into()],
        ..ImportPlan::default()
    };
    let read = read_plan(&plan, Some(home.path()), &AtomicBool::new(false)).unwrap();
    assert!(read[0].bookmarks.is_none());
    assert!(read[0].history.as_ref().is_some_and(Result::is_ok));
    std::fs::write(safari.join("Bookmarks.plist"), b"not a plist").unwrap();
    let read = read_plan(&plan, Some(home.path()), &AtomicBool::new(false)).unwrap();
    assert!(read[0].bookmarks.as_ref().is_some_and(Result::is_err));
}

#[test]
fn safari_is_read_in_timed_parts_and_a_stuck_one_fails_alone() {
    let root = tempfile::tempdir().unwrap();
    let home = copied_home(root.path());
    let direct = case(
        SAFARI,
        &home,
        "",
        "",
        &["bookmarks", "history", "tabs", "cookies"],
        &[],
    );
    read_only_in_timed_parts(root.path(), &direct);
    let mut lost = each_part_fails_alone(&home, &direct);
    lost.sort_unstable();
    assert_eq!(lost, ["bookmarks", "cookies", "history", "tabs"]);
}

#[test]
fn a_stuck_safari_export_fails_every_kind_it_holds() {
    let waits = Hand::waits(|hand, _, read| {
        hand.never_answer();
        read();
    });
    let plan = ImportPlan {
        source_id: SAFARI_EXPORT.into(),
        source_name: "Safari".into(),
        kinds: ["bookmarks", "history", "passwords", "cards"]
            .map(str::to_owned)
            .to_vec(),
        file: Some(fixture("safari/Safari Export.zip").display().to_string()),
        ..ImportPlan::default()
    };
    let read = read_by_hand(&plan, &fixture("home"), waits);
    assert_eq!(
        read[0].unanswered,
        ["bookmarks", "history", "passwords", "cards"]
    );
    assert!(read[0].bookmarks.is_none() && read[0].history.is_none());
}

#[test]
fn a_stuck_dia_sidebar_asks_dia_or_fails_what_only_the_file_has() {
    let plan = dia_plan(&["tabs", "pinnedTabs", "favorites"], false);
    for (asks, refused) in [
        (true, vec!["favorites"]),
        (false, vec!["tabs", "pinnedTabs", "favorites"]),
    ] {
        let waits = Hand::waits(|hand, title, read| {
            if title == "Sidebar" {
                hand.never_answer();
            }
            read();
        });
        let cancel = AtomicBool::new(false);
        let patience = Patience::new(&cancel, waits, &|_| {});
        let key = crate::import_readers::chromium_secrets::derive_key(b"ardia-fixture-secret");
        let answer = || {
            Some(Ok(crate::import_readers::dia_tabs::DiaTabsResult {
                window_count: 1,
                ..Default::default()
            }))
        };
        let read = read_parts(&plan, None, Some(key), asks, &answer, &patience).unwrap();
        assert!(read[0].dia.unreadable);
        for kind in refused {
            assert!(read[0].refused.contains(&kind), "{asks}: {kind}");
        }
    }
}
