use std::path::{Path, PathBuf};
use std::sync::Arc;

use parking_lot::Mutex;

use super::*;
use crate::plugins::folders::hooks_folders;

mod every_order;

fn scratch() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::create_dir_all(root.join("own/ardia")).unwrap();
    (dir, root)
}

fn theme(root: &Path, hooks: &Path) -> ConfigTheme {
    let own = root.join("own/ardia");
    ConfigTheme::new(own.clone(), || {})
        .with_command_line_dir(Some(own.join("config")))
        .with_hooks_dirs(vec![own.clone(), own.join("config"), hooks.to_owned()])
}

fn added(theme: &ConfigTheme) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let Watched { paths, mut names } = theme.to_watch(&ThemeName::Own);
    let mut paths: Vec<_> = paths.into_iter().map(PathBuf::from).collect();
    let mut take = |from_names: bool, path: PathBuf| {
        let list = if from_names { &mut names } else { &mut paths };
        let at = list.iter().position(|one| *one == path);
        list.remove(at.unwrap_or_else(|| panic!("{} isn't watched", path.display())));
    };
    for dir in theme.own_dirs() {
        if !FolderWatcher::WATCHES_ONE_FOLDER_ALONE {
            take(false, dir.clone());
            continue;
        }
        if !dir.is_dir() {
            take(true, dir.clone());
        }
        take(true, dir.join(CONFIG_FILE));
        take(true, dir.join(HOOKS_FILE));
    }
    (paths, names)
}

fn nothing() -> (Vec<PathBuf>, Vec<PathBuf>) {
    Default::default()
}

#[test]
fn every_folder_hooks_are_read_from_is_watched() {
    use crate::coordinator::{AppCoordinator, CoordinatorConfig};
    use ardia_engine::{BrowserEngine, MockBrowserEngine};

    let _scope = crate::control_scope::ControlScope::isolated();
    let (_dir, root) = scratch();
    let config = root.join("own/ardia");
    let data = root.join("data");
    let wired = |scratch: bool| {
        let store = Arc::new(crate::test_fixtures::fresh_store(
            ardia_state::ids::IdGen::with_launch("hooks-watch"),
        ));
        let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
        let app = AppCoordinator::new(
            store,
            engine,
            CoordinatorConfig {
                data_dir: Some(data.clone()),
                scratch,
                ..CoordinatorConfig::default()
            },
        );
        crate::config_theme::wired(&app, config.clone())
    };
    let folders: Vec<_> = hooks_folders(&config, Some(&data)).collect();
    let others = usize::from(ardia_platform::OsKind::current().is_linux()) * 2;
    assert_eq!(folders.len(), 1 + others);
    let mut outside: Vec<_> = folders
        .iter()
        .skip(2)
        .flat_map(|folder| links_and_end(&folder.join(HOOKS_FILE)))
        .collect();
    outside.sort();
    assert_eq!(outside.is_empty(), others == 0);
    assert_eq!(added(&wired(false)).1, outside);
    assert_eq!(added(&wired(true)), nothing());
}

#[test]
fn only_the_hooks_file_is_watched_outside_the_apps_own_folders() {
    let (_dir, root) = scratch();
    let hooks = root.join("home/ardia");
    let file = hooks.join(HOOKS_FILE);
    let name_only = (Vec::new(), vec![file.clone()]);
    assert_eq!(added(&theme(&root, &hooks)), name_only);
    std::fs::create_dir_all(hooks.join("large/tree")).unwrap();
    assert_eq!(added(&theme(&root, &hooks)), name_only);
    std::fs::create_dir(&file).unwrap();
    assert_eq!(added(&theme(&root, &hooks)), name_only);
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, "{}").unwrap();
    let with_file = (vec![file.clone()], vec![file]);
    assert_eq!(added(&theme(&root, &hooks)), with_file);
    for own in ["own/ardia", "own/ardia/config"] {
        assert_eq!(added(&theme(&root, &root.join(own))), nothing(), "{own}");
    }
}

#[cfg(unix)]
#[test]
fn each_link_on_the_way_to_the_hooks_file_is_watched_by_name() {
    use std::os::unix::fs::symlink;

    let (_dir, root) = scratch();
    let link = |target: &str, at: &str| symlink(target, root.join(at)).unwrap();
    let watched = |hooks: &str, files: &[&str], names: &[&str]| {
        let full = |list: &[&str]| list.iter().map(|at| root.join(at)).collect::<Vec<_>>();
        assert_eq!(
            added(&theme(&root, &root.join(hooks))),
            (full(files), full(names)),
            "{hooks}"
        );
    };
    std::fs::create_dir(root.join("home")).unwrap();
    link("own", "same");
    watched("same/ardia", &[], &["same"]);

    link("./store/ardia", "folder");
    let file = "store/ardia/hooks.json";
    watched("folder", &[], &["folder", file]);
    std::fs::create_dir_all(root.join("store/ardia")).unwrap();
    std::fs::write(root.join(file), "{}").unwrap();
    watched("folder", &[file], &["folder", file]);

    link("../store/one.json", "home/hooks.json");
    link("ardia/../two.json", "store/one.json");
    let names = ["home/hooks.json", "store/one.json", "store/two.json"];
    watched("home", &[], &names);
    std::fs::write(root.join("store/two.json"), "{}").unwrap();
    watched("home", &["store/two.json"], &names);

    std::fs::create_dir(root.join("top")).unwrap();
    link("/", "top/hooks.json");
    watched("top", &[], &["top/hooks.json"]);

    link("endless", "endless");
    watched("endless", &[], &["endless"]);

    let ours = |files: &[&str], links: &[&str], end: &str| {
        let hidden = !FolderWatcher::WATCHES_ONE_FOLDER_ALONE && !files.is_empty();
        let mut names = links.to_vec();
        names.extend((!hidden).then_some(end));
        names.sort_unstable();
        watched("own/ardia", files, &names);
    };
    let two = "store/two.json";
    link("../../store/two.json", "own/ardia/hooks.json");
    ours(&[two], &[], two);
    std::fs::remove_file(root.join(two)).unwrap();
    ours(&[], &[], two);
    link("ardia", "store/now");
    let relink = |target: &str| {
        std::fs::remove_file(root.join("own/ardia/hooks.json")).unwrap();
        link(target, "own/ardia/hooks.json");
    };
    relink("../../store/now/hooks.json");
    ours(&[file], &["store/now"], file);
    link("../../store/now", "own/ardia/themes");
    relink("themes/hooks.json");
    let in_the_config_folder = usize::from(FolderWatcher::WATCHES_ONE_FOLDER_ALONE);
    let links = ["store/now", "own/ardia/themes"];
    ours(&[file], &links[..1 + in_the_config_folder], file);
    relink("hooks.json");
    watched("own/ardia", &[], &[]);
}

#[cfg(unix)]
#[test]
fn a_linked_hooks_file_adds_no_folder_and_no_neighbour_of_its_target() {
    let (_dir, root) = scratch();
    let store = root.join("store");
    std::fs::create_dir_all(store.join("package/share")).unwrap();
    let real = store.join("rules.json");
    std::fs::write(&real, "{}").unwrap();
    std::os::unix::fs::symlink(&real, root.join("own/ardia/hooks.json")).unwrap();
    let theme = theme(&root, &root.join("own/ardia"));
    let Watched { paths, names } = theme.to_watch(&ThemeName::Own);
    let watched: Vec<_> = paths.iter().map(PathBuf::from).chain(names).collect();
    assert!(watched.contains(&real));
    assert!(
        watched
            .iter()
            .all(|path| path == &real || !path.starts_with(&store))
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_hooks_file_or_folder_leaves_the_watch_whole() {
    use std::os::unix::fs::PermissionsExt;

    let (_dir, root) = scratch();
    let hooks = root.join("home/ardia");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(hooks.join(HOOKS_FILE), "{}").unwrap();
    let set = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let empty = root.join("home/empty");
    std::fs::create_dir(&empty).unwrap();
    let file = hooks.join(HOOKS_FILE);
    for (hooks, path, closed) in [
        (&hooks, &file, 0),
        (&hooks, &hooks, 0),
        (&empty, &empty, 0),
        (&empty, &empty, 0o311),
    ] {
        let mode = std::fs::metadata(path).unwrap().permissions().mode();
        set(path, closed);
        let theme = Arc::new(theme(&root, hooks));
        theme.watch();
        let whole = theme.live_watcher().unwrap().watching();
        theme.stop();
        set(path, mode);
        assert!(whole, "{} {closed:o}", path.display());
    }
}

#[test]
fn a_change_behind_the_apps_own_linked_hooks_file_is_told_on_every_system() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[cfg(unix)]
    use std::os::unix::fs::symlink as link_file;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as link_file;

    let (_dir, root) = scratch();
    let store = root.join("store");
    std::fs::create_dir_all(store.join("package/share")).unwrap();
    let real = store.join("rules.json");
    std::fs::write(&real, "{}").unwrap();
    link_file(&real, root.join("own/ardia/hooks.json")).unwrap();
    let theme = Arc::new(theme(&root, &root.join("own/ardia")));
    let told = Arc::new(AtomicUsize::new(0));
    let tell = Arc::clone(&told);
    theme.on_folder_changed(move || {
        tell.fetch_add(1, Ordering::SeqCst);
    });
    theme.watch();
    for replaced in [false, true, false, true, false] {
        let before = told.load(Ordering::SeqCst);
        crate::folder_watch::write_until_seen(
            |touch| {
                let next = store.join("next.json");
                let at = if replaced { &next } else { &real };
                std::fs::write(at, format!("{{\"touch\":{touch}}}")).unwrap();
                if replaced {
                    std::fs::rename(&next, &real).unwrap();
                }
            },
            || told.load(Ordering::SeqCst) > before,
            if replaced {
                "a replaced file"
            } else {
                "an edit"
            },
        );
    }
    assert!(theme.live_watcher().unwrap().watching());
    theme.stop();
}

#[cfg(unix)]
#[test]
fn every_way_to_save_in_the_other_hooks_folder_is_told() {
    let mut setups = vec![
        "plain",
        "missing",
        "linked folder",
        "linked file",
        "own linked file",
        "own linked twice",
        "own broken config",
        "own config",
        "own linked config",
        "own theme",
    ];
    if FolderWatcher::WATCHES_ONE_FOLDER_ALONE {
        setups.push("command's linked folder");
    }
    std::thread::scope(|scope| {
        for setup in setups {
            scope.spawn(move || save_every_way(setup));
        }
    });
}

#[cfg(unix)]
fn save_every_way(setup: &str) {
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    let (_dir, root) = scratch();
    let home = root.join("home");
    let hooks = if setup.starts_with("own") {
        root.join("own/ardia")
    } else if setup == "command's linked folder" {
        root.join("own/ardia/config")
    } else {
        home.join("ardia")
    };
    let file = hooks.join(match setup {
        "own config" | "own linked config" => CONFIG_FILE,
        "own theme" => "themes/dusk.json",
        _ => HOOKS_FILE,
    });
    let make_folders = || {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        if setup == "own theme" {
            std::fs::write(hooks.join(CONFIG_FILE), r#"{"theme":"dusk"}"#).unwrap();
        }
    };
    std::fs::create_dir_all(root.join("a/ardia")).unwrap();
    std::fs::create_dir_all(root.join("b/ardia")).unwrap();
    let relink = |target: &Path, at: &Path| {
        let next = root.join("next-link");
        symlink(target, &next).unwrap();
        std::fs::rename(&next, at).unwrap();
    };
    match setup {
        "plain" => std::fs::create_dir_all(&hooks).unwrap(),
        "linked folder" | "command's linked folder" => {
            std::fs::create_dir(&home).unwrap();
            relink(&root.join("a/ardia"), &hooks);
        }
        "linked file" | "own linked file" | "own linked config" => {
            std::fs::create_dir_all(&hooks).unwrap();
            relink(&root.join("a/ardia/hooks.json"), &file);
        }
        "own linked twice" => {
            relink(Path::new("ardia/hooks.json"), &root.join("a/now"));
            relink(&root.join("a/now"), &file);
        }
        "own broken config" => std::fs::write(hooks.join("config.json"), "{").unwrap(),
        "own theme" => make_folders(),
        _ => {}
    }
    let theme = Arc::new(theme(&root, &hooks));
    let told = Arc::new(AtomicUsize::new(0));
    let tell = Arc::clone(&told);
    theme.on_folder_changed(move || {
        tell.fetch_add(1, Ordering::SeqCst);
    });
    theme.watch();
    if setup == "own theme" {
        theme.reconcile();
    }
    let seen = |what: &str, save: &dyn Fn(&str)| {
        let mut before = told.load(Ordering::SeqCst);
        let quiet = (0..200).any(|_| {
            std::thread::sleep(Duration::from_millis(300));
            let last = std::mem::replace(&mut before, told.load(Ordering::SeqCst));
            last == before
        });
        assert!(quiet, "{setup}: still told before {what}");
        crate::folder_watch::write_until_seen(
            |touch| save(&format!("{{\"touch\":{touch}}}")),
            || told.load(Ordering::SeqCst) > before,
            &format!("{setup}: {what}"),
        );
    };
    let in_place = |text: &str| std::fs::write(&file, text).unwrap();
    let replaced = |text: &str| {
        let real = std::fs::canonicalize(&file).unwrap();
        let next = real.with_file_name("next");
        std::fs::write(&next, text).unwrap();
        std::fs::rename(&next, &real).unwrap();
    };
    seen("a first save", &|text| {
        make_folders();
        in_place(text);
    });
    seen("an edit in place", &in_place);
    seen("a replaced file", &replaced);
    seen("an edit of the replaced file", &in_place);
    std::fs::write(root.join("b/ardia/hooks.json"), "{}").unwrap();
    match setup {
        "linked folder" | "command's linked folder" => {
            seen("a folder link to another folder", &|_| {
                relink(&root.join("b/ardia"), &hooks);
            });
            seen("an edit in the other folder", &in_place);
        }
        "own linked twice" => {
            seen("the second link to another file", &|_| {
                relink(&root.join("b/ardia/hooks.json"), &root.join("a/now"));
            });
            seen("an edit of the other file", &in_place);
        }
        "linked file" | "own linked file" | "own linked config" | "own broken config" => {
            seen("a file link to another file", &|_| {
                relink(&root.join("b/ardia/hooks.json"), &file);
            });
            seen("an edit of the other file", &in_place);
            seen("a file in the link's place", &|text| {
                let next = hooks.join("next");
                std::fs::write(&next, text).unwrap();
                std::fs::rename(&next, &file).unwrap();
            });
            seen("an edit of that file", &in_place);
        }
        _ => {
            if setup == "own theme" {
                let themes = hooks.join("themes");
                std::fs::write(root.join("b/ardia/dusk.json"), "{}").unwrap();
                seen("a link in the place of the themes folder", &|_| {
                    let _ = std::fs::rename(&themes, root.join("themes-before"));
                    relink(&root.join("b/ardia"), &themes);
                });
                seen("an edit behind that link", &in_place);
                std::fs::remove_file(&themes).unwrap();
            }
            seen("a folder made again", &|text| {
                std::fs::remove_dir_all(&hooks).unwrap();
                make_folders();
                in_place(text);
            });
            seen("an edit in the folder made again", &in_place);
        }
    }
    theme.stop();
}

#[test]
fn the_browsers_own_files_beside_the_config_are_never_watched() {
    let (_dir, root) = scratch();
    let config = root.join("own/ardia");
    for folder in ["Default/WebStorage/1", "Default/IndexedDB", "themes"] {
        std::fs::create_dir_all(config.join(folder)).unwrap();
    }
    for file in ["Local State", "themes/dusk.json"] {
        std::fs::write(config.join(file), "{}").unwrap();
    }
    std::fs::write(config.join(CONFIG_FILE), r#"{"theme":"dusk"}"#).unwrap();
    let theme = theme(&root, &root.join("home/ardia"));
    let Watched { paths, .. } = theme.to_watch(&ThemeName::File("dusk".into()));
    let folders: Vec<_> = paths
        .into_iter()
        .map(PathBuf::from)
        .filter(|path| !path.is_file())
        .collect();
    if FolderWatcher::WATCHES_ONE_FOLDER_ALONE {
        assert_eq!(folders, Vec::<PathBuf>::new());
    } else {
        assert_eq!(folders, [config.clone(), config.join("config")]);
    }
}

#[cfg(unix)]
#[test]
fn a_linked_config_or_theme_never_watches_the_folder_it_leads_to() {
    use std::os::unix::fs::symlink;

    for there in [true, false] {
        let (_dir, root) = scratch();
        let apps = root.join("apps");
        std::fs::create_dir_all(apps.join("other-app/Cache")).unwrap();
        for (link, target) in [
            (CONFIG_FILE, "ardia.json"),
            ("themes", "ardia-themes"),
            (HOOKS_FILE, "rules.json"),
        ] {
            symlink(apps.join(target), root.join("own/ardia").join(link)).unwrap();
        }
        if there {
            std::fs::create_dir(apps.join("ardia-themes")).unwrap();
            for file in ["ardia.json", "ardia-themes/dusk.json", "rules.json"] {
                std::fs::write(apps.join(file), "{}").unwrap();
            }
        }
        let theme = theme(&root, &root.join("home/ardia"));
        let watched = theme.to_watch(&ThemeName::File("dusk".into()));
        for file in ["ardia.json", "ardia-themes/dusk.json", "rules.json"] {
            assert!(watched.reports(&apps.join(file)), "{file} {there}");
        }
        for path in watched.paths.iter().map(Path::new) {
            assert!(!path.starts_with(&apps) || path.is_file(), "{path:?}");
            assert!(!apps.starts_with(path), "{path:?}");
        }
    }
}

#[test]
fn a_save_between_the_read_and_the_new_watch_is_read_before_the_read_ends() {
    let (_dir, root) = scratch();
    let config = root.join("own/ardia").join(CONFIG_FILE);
    let theme = Arc::new(theme(&root, &root.join("home/ardia")));
    let here = std::thread::current().id();
    let read = Arc::new(Mutex::new(Vec::new()));
    let reads = Arc::clone(&read);
    theme.on_settings(move |doc| {
        if std::thread::current().id() == here {
            reads.lock().push(doc["touch"].clone());
        }
        Vec::new()
    });
    std::fs::write(&config, r#"{"touch":1}"#).unwrap();
    theme.watch();
    theme.once_a_watcher_is_used(move |_| {
        std::fs::write(config, r#"{"touch":2}"#).unwrap();
    });
    *theme.watched.lock() = Watched::default();
    theme.reconcile();
    assert_eq!(read.lock().last(), Some(&serde_json::json!(2)));
    theme.stop();
}

#[test]
fn every_save_of_the_config_is_read_on_every_system() {
    let (_dir, root) = scratch();
    let config = root.join("own/ardia").join(CONFIG_FILE);
    let theme = Arc::new(theme(&root, &root.join("home/ardia")));
    let read = Arc::new(Mutex::new(serde_json::Value::Null));
    let reads = Arc::clone(&read);
    theme.on_settings(move |doc| {
        *reads.lock() = doc["touch"].clone();
        Vec::new()
    });
    theme.watch();
    for (round, replaced) in [false, true, false, true, false].into_iter().enumerate() {
        crate::folder_watch::write_until_seen(
            |touch| {
                let text = format!("{{\"touch\":\"{round} {touch}\"}}");
                let next = config.with_file_name("next.json");
                let at = if replaced { &next } else { &config };
                std::fs::write(at, text).unwrap();
                if replaced {
                    std::fs::rename(&next, &config).unwrap();
                }
            },
            || {
                let read = read.lock();
                let round = format!("{round} ");
                read.as_str().is_some_and(|text| text.starts_with(&round))
            },
            if replaced {
                "a replaced config"
            } else {
                "an edit"
            },
        );
    }
    assert!(theme.live_watcher().unwrap().watching());
    theme.stop();
}
