use super::*;
use crate::import_readers::copy_tree;

const OPERAS: [(&str, &str, &str); 2] = [
    ("opera", "Opera", "Opera Software/Opera Stable"),
    ("operaGX", "Opera GX", "Opera Software/Opera GX Stable"),
];

fn opera_used(roaming: &Path, folder: &str, profile: &str) -> PathBuf {
    let root = roaming.join(folder);
    copy_tree(&mac_support("Google/Chrome/Default"), &root.join(profile));
    let state = r#"{"profile":{"info_cache":{"Default":{"name":""}},"last_used":"Default","profiles_order":["Default","Default"]}}"#;
    std::fs::write(root.join("Local State"), state).unwrap();
    root
}

fn found(places: &Places) -> Vec<ImportBrowser> {
    detect_browsers_at(places, &|_| false)
}

#[test]
fn windows_opera_and_opera_gx_are_found_and_read_in_the_roaming_folder() {
    let moved = tempfile::tempdir().unwrap();
    for (id, name, folder) in OPERAS {
        for profile in ["Default", "."] {
            for redirected in [false, true] {
                let home = tempfile::tempdir().unwrap();
                let case = format!("{id}, {profile}, redirected: {redirected}");
                let roaming = if redirected {
                    moved.path().join(case.replace([',', ':'], ""))
                } else {
                    home.path().join("AppData/Roaming")
                };
                let places = Places {
                    roaming: redirected.then(|| roaming.clone()),
                    ..Places::on(Platform::Windows, home.path())
                };
                let cache = home.path().join("AppData/Local").join(folder);
                std::fs::create_dir_all(cache.join("Default/Cache")).unwrap();
                std::fs::create_dir_all(roaming.join(folder)).unwrap();
                assert!(found(&places).is_empty(), "no profile: {case}");

                let root = opera_used(&roaming, folder, profile);
                let browsers = found(&places);
                assert_eq!(browsers.len(), 1, "{case}");
                let opera = &browsers[0];
                assert_eq!((opera.id.as_str(), opera.name.as_str()), (id, name));
                assert_eq!(opera.profiles.len(), 1, "{case}");
                assert_eq!(opera.profiles[0].id, profile);
                assert_eq!(opera.profiles[0].name, "Default");
                assert_eq!(Path::new(&opera.profiles[0].path), root.join(profile));
                for kind in ["bookmarks", "history", "passwords", "cookies"] {
                    assert!(opera.kinds.iter().any(|k| k == kind), "{kind}: {case}");
                }

                let plan = ImportPlan {
                    source_id: opera.id.clone(),
                    source_name: opera.name.clone(),
                    profiles: opera.profiles.clone(),
                    kinds: ["bookmarks", "history"].map(str::to_owned).to_vec(),
                    ..Default::default()
                };
                let read =
                    crate::import_run::read_plan(&plan, None, &AtomicBool::new(false)).unwrap();
                let bookmarks = read[0].bookmarks.as_ref().unwrap().as_ref().unwrap();
                let history = read[0].history.as_ref().unwrap().as_ref().unwrap();
                assert!(bookmarks.link_count() > 0 && !history.is_empty(), "{case}");
            }
        }
    }
}

#[test]
fn windows_opera_and_opera_gx_are_told_apart() {
    let home = tempfile::tempdir().unwrap();
    let roaming = home.path().join("AppData/Roaming");
    for (_, _, folder) in OPERAS {
        opera_used(&roaming, folder, "Default");
    }
    let browsers = found(&Places::on(Platform::Windows, home.path()));
    let listed: Vec<_> = browsers
        .iter()
        .map(|b| (b.id.as_str(), PathBuf::from(&b.profiles[0].path)))
        .collect();
    let expected = OPERAS.map(|(id, _, folder)| (id, roaming.join(folder).join("Default")));
    assert_eq!(listed, expected);
}
