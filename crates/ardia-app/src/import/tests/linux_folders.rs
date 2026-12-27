use std::time::{Duration, SystemTime};

use super::*;

const PAIRS: [(&str, &str, &str); 7] = [
    ("zen", ".zen", ".config/zen"),
    ("zen", ".zen", ".var/app/app.zen_browser.zen/.zen"),
    ("zen", ".zen", ".var/app/app.zen_browser.zen/config/zen"),
    ("firefox", ".mozilla/firefox", ".config/mozilla/firefox"),
    (
        "firefox",
        ".mozilla/firefox",
        ".var/app/org.mozilla.firefox/.mozilla/firefox",
    ),
    (
        "firefox",
        ".mozilla/firefox",
        ".var/app/org.mozilla.firefox/config/mozilla/firefox",
    ),
    (
        "firefox",
        ".mozilla/firefox",
        "snap/firefox/common/.mozilla/firefox",
    ),
];

fn used(root: &Path, profile: &str, at: u64) {
    let dir = root.join(profile);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        root.join("profiles.ini"),
        format!("[Profile0]\nName={profile}\nIsRelative=1\nPath={profile}\nDefault=1\n"),
    )
    .unwrap();
    std::fs::File::create(dir.join("places.sqlite"))
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at))
        .unwrap();
}

fn found_in(places: &Places) -> Vec<(String, Vec<String>)> {
    detect_browsers_at(places, &|_| false)
        .into_iter()
        .map(|browser| {
            let profiles = browser.profiles.into_iter().map(|p| p.id).collect();
            (browser.id, profiles)
        })
        .collect()
}

fn found(home: &Path) -> Vec<(String, Vec<String>)> {
    found_in(&Places::on(Platform::Linux, home))
}

fn only(id: &str, profile: &str) -> Vec<(String, Vec<String>)> {
    vec![(id.to_owned(), vec![profile.to_owned()])]
}

#[test]
fn firefox_and_zen_are_found_in_their_old_folder_and_in_their_new_one() {
    for (id, old, new) in PAIRS {
        for folder in [old, new] {
            let home = tempfile::tempdir().unwrap();
            used(&home.path().join(folder), "a.default", 100);
            assert_eq!(found(home.path()), only(id, "a.default"), "{folder}");
        }
    }
}

#[test]
fn with_both_folders_the_one_used_last_is_read() {
    for (id, old, new) in PAIRS {
        for (old_at, new_at, wanted) in [
            (100, 200, "new.default"),
            (200, 100, "old.default"),
            (100, 100, "old.default"),
        ] {
            let home = tempfile::tempdir().unwrap();
            used(&home.path().join(old), "old.default", old_at);
            used(&home.path().join(new), "new.default", new_at);
            assert_eq!(found(home.path()), only(id, wanted), "{old_at} {new_at}");
        }
    }
}

#[test]
fn zen_from_flathub_brings_its_spaces_past_an_older_folder_left_behind() {
    let home = tempfile::tempdir().unwrap();
    let left_behind = home.path().join(".zen");
    used(&left_behind, "default", 100);
    let root = home.path().join(".var/app/app.zen_browser.zen/.zen");
    let id = "5cmap8yd.Default (release)";
    used(&root, id, 200);
    copy_tree(
        &mac_support("zen/Profiles/zen12345.Default (release)"),
        &root.join(id),
    );
    let browsers = detect_browsers_at(&Places::on(Platform::Linux, home.path()), &|_| false);
    assert_eq!(browsers.len(), 1);
    let zen = &browsers[0];
    assert_eq!((zen.id.as_str(), zen.name.as_str()), ("zen", "Zen"));
    assert_eq!(zen.profiles.len(), 1);
    let profile = &zen.profiles[0];
    assert_eq!(Path::new(&profile.path), root.join(id));
    let spaces: Vec<_> = profile
        .spaces
        .iter()
        .map(|space| (space.name.as_str(), space.pinned_count, space.tab_count))
        .collect();
    assert_eq!(spaces, [("Work", 5, 2), ("Space 2", 2, 1)]);
    for kind in ["spaces", "pinnedTabs", "tabs", "favorites"] {
        assert!(zen.kinds.iter().any(|found| found == kind), "{kind}");
    }
}

#[test]
fn a_folder_without_profiles_never_hides_the_other_one() {
    for (id, old, new) in PAIRS {
        for (empty, full) in [(old, new), (new, old)] {
            let home = tempfile::tempdir().unwrap();
            used(&home.path().join(full), "a.default", 100);
            std::fs::create_dir_all(home.path().join(empty)).unwrap();
            assert_eq!(found(home.path()), only(id, "a.default"), "empty {empty}");
            std::fs::write(
                home.path().join(empty).join("profiles.ini"),
                "[Profile0]\nName=Gone\nIsRelative=1\nPath=gone.default\n",
            )
            .unwrap();
            assert_eq!(found(home.path()), only(id, "a.default"), "gone {empty}");
        }
    }
}

#[test]
fn a_config_folder_set_elsewhere_is_read_and_the_usual_one_still_counts() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let places = Places {
        config: Some(elsewhere.path().to_path_buf()),
        ..Places::on(Platform::Linux, home.path())
    };
    let chrome = |config: &Path| {
        let profile = config.join("google-chrome/Default");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("Bookmarks"), "{}").unwrap();
    };
    used(&home.path().join(".config/zen"), "usual.default", 100);
    chrome(&home.path().join(".config"));
    let mut listed = only("chrome", "Default");
    listed.extend(only("zen", "usual.default"));
    assert_eq!(found_in(&places), listed);

    used(&elsewhere.path().join("zen"), "elsewhere.default", 200);
    chrome(elsewhere.path());
    let browsers = detect_browsers_at(&places, &|_| false);
    assert_eq!(browsers.len(), 2);
    for browser in browsers {
        assert_eq!(browser.profiles.len(), 1, "{}", browser.id);
        assert!(
            Path::new(&browser.profiles[0].path).starts_with(elsewhere.path()),
            "{}",
            browser.id
        );
    }
}

#[test]
fn an_empty_config_folder_never_hides_a_chromium_profile() {
    let chromium = ["google-chrome", "chromium", "BraveSoftware/Brave-Browser"];
    for folder in chromium {
        let home = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let places = Places {
            config: Some(elsewhere.path().to_path_buf()),
            ..Places::on(Platform::Linux, home.path())
        };
        let usual = home.path().join(".config").join(folder);
        let configured = elsewhere.path().join(folder);
        let local_state = |root: &Path, at: u64| {
            std::fs::File::create(root.join("Local State"))
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at))
                .unwrap();
        };
        let profile_in = |root: &Path| {
            std::fs::create_dir_all(root.join("Default")).unwrap();
            std::fs::write(root.join("Default/Bookmarks"), "{}").unwrap();
        };
        let read_from = || {
            let browsers = detect_browsers_at(&places, &|_| false);
            assert_eq!(browsers.len(), 1, "{folder}");
            assert_eq!(browsers[0].profiles.len(), 1, "{folder}");
            PathBuf::from(&browsers[0].profiles[0].path)
        };
        profile_in(&usual);
        local_state(&usual, 100);

        std::fs::create_dir_all(&configured).unwrap();
        assert!(read_from().starts_with(&usual), "empty {folder}");
        std::fs::create_dir_all(configured.join("Default")).unwrap();
        local_state(&configured, 200);
        assert!(read_from().starts_with(&usual), "no profile in {folder}");

        profile_in(&configured);
        assert!(read_from().starts_with(&configured), "used last {folder}");
        local_state(&usual, 300);
        assert!(read_from().starts_with(&usual), "used last {folder}");
    }
}

const OPERA_FOLDERS: [&str; 3] = [
    ".config/opera",
    ".var/app/com.opera.Opera/config/opera",
    "snap/opera/current/.config/opera",
];

fn opera_used(root: &Path, profile: &str, at: u64) {
    let into = root.join(profile);
    copy_tree(&mac_support("Google/Chrome/Default"), &into);
    std::fs::remove_dir_all(into.join("Sessions")).unwrap();
    std::fs::create_dir(into.join("Sessions")).unwrap();
    std::fs::copy(
        crate::import_readers::fixture("misc/opera-142-session"),
        into.join("Sessions/Session_13442820273645382"),
    )
    .unwrap();
    let state = r#"{"profile":{"info_cache":{"Default":{"name":""}},"last_used":"Default"}}"#;
    let file = root.join("Local State");
    std::fs::write(&file, state).unwrap();
    std::fs::File::options()
        .write(true)
        .open(file)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at))
        .unwrap();
}

#[test]
fn opera_is_found_and_read_where_each_of_its_packages_keeps_it() {
    let kinds = ["bookmarks", "history", "passwords", "cookies"];
    for folder in OPERA_FOLDERS {
        for id in ["Default", "."] {
            let home = tempfile::tempdir().unwrap();
            let root = home.path().join(folder);
            std::fs::create_dir_all(root.join("NativeMessagingHosts")).unwrap();
            assert!(found(home.path()).is_empty(), "no profile in {folder}");
            opera_used(&root, id, 100);

            let places = Places::on(Platform::Linux, home.path());
            let browsers = detect_browsers_at(&places, &|_| false);
            assert_eq!(browsers.len(), 1, "{folder}, {id}");
            let opera = &browsers[0];
            assert_eq!((opera.id.as_str(), opera.name.as_str()), ("opera", "Opera"));
            assert_eq!(opera.profiles.len(), 1, "{folder}, {id}");
            let profile = &opera.profiles[0];
            assert_eq!(
                (profile.id.as_str(), profile.name.as_str()),
                (id, "Default")
            );
            assert_eq!(Path::new(&profile.path), root.join(id));
            let named = profile_to_import(definition("opera").unwrap(), root.clone());
            assert_eq!(named, root.join(id), "an import by name");
            for kind in kinds {
                assert!(opera.kinds.iter().any(|found| found == kind), "{kind}");
            }

            let plan = ardia_ui::host_data::ImportPlan {
                source_id: opera.id.clone(),
                source_name: opera.name.clone(),
                profiles: opera.profiles.clone(),
                kinds: ["bookmarks", "history", "tabs"].map(str::to_owned).to_vec(),
                ..Default::default()
            };
            let read = crate::import_run::read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
            let bookmarks = read[0].bookmarks.as_ref().unwrap().as_ref().unwrap();
            let history = read[0].history.as_ref().unwrap().as_ref().unwrap();
            assert!(
                bookmarks.link_count() > 0 && !history.is_empty(),
                "{folder}, {id}"
            );
            assert!(!profile.tabs_need_key, "{folder}, {id}");
            assert_eq!(read[0].tabs.as_ref().unwrap().as_ref().unwrap().len(), 2);
        }
    }
}

#[test]
fn opera_by_name_reads_the_main_profile_before_a_side_profile() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join(OPERA_FOLDERS[0]);
    let named = || profile_to_import(definition("opera").unwrap(), root.clone());
    let state = |last_used: &str| {
        let text = format!(r#"{{"profile":{{"last_used":"{last_used}"}}}}"#);
        std::fs::write(root.join("Local State"), text).unwrap();
    };
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("Web Data"), "").unwrap();
    assert_eq!(named(), root, "a folder with nothing but form data");
    opera_used(&root, "_side_profiles/work", 100);
    state("_side_profiles/work");
    assert_eq!(named(), root.join("_side_profiles/work"));
    opera_used(&root, ".", 100);
    state("_side_profiles/work");
    assert_eq!(named(), root);
    opera_used(&root, "Default", 100);
    state("_side_profiles/work");
    assert_eq!(named(), root.join("Default"));
}

#[test]
fn the_opera_used_last_is_read_when_there_are_more() {
    for (used_last, older) in [(0, 1), (1, 2), (2, 0)] {
        let home = tempfile::tempdir().unwrap();
        let root = |at: usize| home.path().join(OPERA_FOLDERS[at]);
        opera_used(&root(older), "Default", 100);
        opera_used(&root(used_last), "Default", 200);
        let browsers = detect_browsers_at(&Places::on(Platform::Linux, home.path()), &|_| false);
        assert_eq!(browsers.len(), 1);
        assert_eq!(
            Path::new(&browsers[0].profiles[0].path),
            root(used_last).join("Default")
        );
    }
}

#[test]
fn an_import_by_name_reads_a_profile_that_is_there() {
    let home = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let places = Places {
        config: Some(elsewhere.path().to_path_buf()),
        ..Places::on(Platform::Linux, home.path())
    };
    let chrome = definition("chrome").unwrap();
    let named = || profile_to_import(chrome, chrome.data_dir_in(&places).unwrap());
    let profile_in = |root: &Path, profile: &str, at: u64| {
        std::fs::create_dir_all(root.join(profile)).unwrap();
        std::fs::write(root.join(profile).join("Bookmarks"), "{}").unwrap();
        std::fs::File::create(root.join("Local State"))
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(at))
            .unwrap();
    };
    let usual = home.path().join(".config/google-chrome");
    let configured = elsewhere.path().join("google-chrome");
    assert!(named().ends_with("google-chrome/Default"));
    profile_in(&usual, "Default", 100);
    assert_eq!(named(), usual.join("Default"));
    profile_in(&configured, "Profile 1", 200);
    assert_eq!(named(), configured.join("Profile 1"));
    profile_in(&configured, "Default", 200);
    assert_eq!(named(), configured.join("Default"));
}

#[cfg(unix)]
#[test]
fn a_linked_folder_never_lists_the_same_profile_twice() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let new = home.path().join(".config/zen");
    used(&new, "a.default", 100);
    symlink(&new, home.path().join(".zen")).unwrap();
    assert_eq!(found(home.path()), only("zen", "a.default"));
    symlink(new.join("a.default"), new.join("linked.default")).unwrap();
    std::fs::write(
        new.join("profiles.ini"),
        "[Profile0]\nName=A\nPath=a.default\nDefault=1\n[Profile1]\nName=B\nPath=linked.default\n",
    )
    .unwrap();
    assert_eq!(found(home.path()), only("zen", "a.default"));
}
