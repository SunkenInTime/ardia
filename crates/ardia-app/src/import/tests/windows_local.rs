use super::*;
use crate::import_readers::copy_tree;

const LOCAL: [(&str, &str, &str); 5] = [
    (
        "braveOrigin",
        "Brave Origin",
        "BraveSoftware/Brave-Origin/User Data",
    ),
    (
        "braveOriginBeta",
        "Brave Origin Beta",
        "BraveSoftware/Brave-Origin-Beta/User Data",
    ),
    (
        "braveOriginNightly",
        "Brave Origin Nightly",
        "BraveSoftware/Brave-Origin-Nightly/User Data",
    ),
    ("helium", "Helium", "imput/Helium/User Data"),
    ("aside", "Aside", "Aside/User Data"),
];

fn plan_for(browser: &ImportBrowser, kinds: &[&str]) -> ImportPlan {
    ImportPlan {
        source_id: browser.id.clone(),
        source_name: browser.name.clone(),
        profiles: browser.profiles.clone(),
        kinds: kinds.iter().map(|kind| kind.to_string()).collect(),
        ..Default::default()
    }
}

#[test]
fn windows_helium_aside_and_every_brave_origin_are_found_read_and_told_apart() {
    let home = tempfile::tempdir().unwrap();
    let local = home.path().join("AppData/Local");
    let places = Places::on(Platform::Windows, home.path());
    for (at, (id, name, folder)) in LOCAL.into_iter().enumerate() {
        assert_eq!(detect_browsers_at(&places, &|_| false).len(), at, "{id}");
        let used = local.join(folder).join("Default");
        copy_tree(&mac_support("Google/Chrome/Default"), &used);
        let browsers = detect_browsers_at(&places, &|_| false);
        let browser = browsers.iter().find(|b| b.id == id).expect(id);
        assert_eq!((browsers.len(), browser.name.as_str()), (at + 1, name));
        assert_eq!(browser.profiles.len(), 1, "{id}");
        assert_eq!(Path::new(&browser.profiles[0].path), used);
        let plan = plan_for(browser, &["bookmarks", "history"]);
        let read = crate::import_run::read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
        let bookmarks = read[0].bookmarks.as_ref().unwrap().as_ref().unwrap();
        let history = read[0].history.as_ref().unwrap().as_ref().unwrap();
        assert!(bookmarks.link_count() > 0 && !history.is_empty(), "{id}");
    }
}

#[test]
fn windows_browsers_without_a_folder_are_left_out_on_purpose() {
    let home = tempfile::tempdir().unwrap();
    let places = Places::on(Platform::Windows, home.path());
    let without: Vec<_> = BROWSERS
        .iter()
        .filter(|browser| browser.data_dir_in(&places).is_none())
        .map(|browser| browser.id)
        .collect();
    assert_eq!(
        without,
        ["arc", "safari", "braveDev", "vivaldiSnapshot", "island"]
    );
}

#[cfg(windows)]
#[test]
fn windows_passwords_and_cookies_open_with_the_key_windows_protects() {
    use crate::import_readers::{dpapi, sqlite::write_database};
    use base64::Engine as _;
    const KEY: [u8; 32] = [0x24; 32];
    const PASSWORD: &str =
        "7631300303030303030303030303031f8f89a5ea602d3fc9302dedd863c58dbc0ea467cc0e852030f9080a";
    const COOKIE: &str = "76313005050505050505050505050593abddfd4df81cc9afeaee7fad20f413544b7f6aac76d438dfe9c3d89d39122caad3b3b36f4d5908e7a6ce6184e2596c0adf9fd965d830cc05";
    let protected = dpapi::protect(&KEY, None, "Ardia test").unwrap();
    let sealed = [b"DPAPI".as_slice(), &protected].concat();
    let encrypted_key = base64::engine::general_purpose::STANDARD.encode(sealed);
    let state = json!({ "os_crypt": { "encrypted_key": encrypted_key } }).to_string();
    let places_of = [
        ("chrome", "Local/Google/Chrome/User Data"),
        ("helium", "Local/imput/Helium/User Data"),
        ("opera", "Roaming/Opera Software/Opera Stable"),
    ];
    for (id, folder) in places_of {
        for keyed in [true, false] {
            let home = tempfile::tempdir().unwrap();
            let root = home.path().join("AppData").join(folder);
            let profile = root.join("Default");
            std::fs::create_dir_all(profile.join("Network")).unwrap();
            let state = if keyed { state.as_str() } else { "{}" };
            std::fs::write(root.join("Local State"), state).unwrap();
            write_database(
                &profile.join("Login Data"),
                &format!(
                    "CREATE TABLE logins(origin_url TEXT, username_value TEXT, password_value BLOB, signon_realm TEXT, blacklisted_by_user INTEGER);
                     INSERT INTO logins VALUES ('https://probe.example/', 'ada', X'{PASSWORD}', 'https://probe.example/', 0);"
                ),
            );
            write_database(
                &profile.join("Network/Cookies"),
                &format!(
                    "CREATE TABLE meta(key TEXT, value TEXT);
                     INSERT INTO meta VALUES ('version', '24');
                     CREATE TABLE cookies(host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB, path TEXT, has_expires INTEGER);
                     INSERT INTO cookies VALUES ('.probe.example', 'session', '', X'{COOKIE}', '/', 0);"
                ),
            );
            let places = Places::on(Platform::Windows, home.path());
            let browsers = detect_browsers_at(&places, &|_| false);
            let browser = browsers.iter().find(|b| b.id == id).expect(id);
            let plan = plan_for(browser, &["passwords", "cookies"]);
            let read = crate::import_run::read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
            if !keyed {
                assert!(matches!(read[0].passwords, Some(Err(_))), "{id}");
                assert!(matches!(read[0].cookies, Some(Err(_))), "{id}");
            }
            let passwords: Vec<_> = read[0]
                .passwords
                .iter()
                .flatten()
                .flatten()
                .map(|found| (found.username.as_str(), found.password.as_str()))
                .collect();
            let cookies: Vec<_> = read[0]
                .cookies
                .iter()
                .flatten()
                .flatten()
                .map(|found| (found.name.as_str(), found.value.as_str()))
                .collect();
            let opened = usize::from(keyed);
            assert_eq!(passwords, [("ada", "from windows")][..opened], "{id}");
            assert_eq!(cookies, [("session", "signed-in")][..opened], "{id}");
        }
    }
}
