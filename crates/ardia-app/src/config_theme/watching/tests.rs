use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::*;
use crate::plugins::folders::hooks_folders;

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
    let before = theme.watch_paths(&ThemeName::Own);
    let Watched { paths, names } = theme.to_watch(&ThemeName::Own);
    assert_eq!(paths[..before.len()], before);
    let files = paths[before.len()..].iter().map(PathBuf::from).collect();
    (files, names)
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
    for own in ["own/ardia", "own/ardia/config", "own/ardia/deeper"] {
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

    link("../../store/two.json", "own/ardia/hooks.json");
    watched("own/ardia", &[], &[]);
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

#[cfg(unix)]
#[test]
fn every_way_to_save_in_the_other_hooks_folder_is_told() {
    let setups = ["plain", "missing", "linked folder", "linked file"];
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
    let hooks = home.join("ardia");
    let file = hooks.join(HOOKS_FILE);
    std::fs::create_dir_all(root.join("a/ardia")).unwrap();
    std::fs::create_dir_all(root.join("b/ardia")).unwrap();
    let relink = |target: &Path, at: &Path| {
        let next = root.join("next-link");
        symlink(target, &next).unwrap();
        std::fs::rename(&next, at).unwrap();
    };
    match setup {
        "plain" => std::fs::create_dir_all(&hooks).unwrap(),
        "linked folder" => {
            std::fs::create_dir(&home).unwrap();
            relink(&root.join("a/ardia"), &hooks);
        }
        "linked file" => {
            std::fs::create_dir_all(&hooks).unwrap();
            relink(&root.join("a/ardia/hooks.json"), &file);
        }
        _ => {}
    }
    let theme = Arc::new(theme(&root, &hooks));
    let told = Arc::new(AtomicUsize::new(0));
    let tell = Arc::clone(&told);
    theme.on_folder_changed(move || {
        tell.fetch_add(1, Ordering::SeqCst);
    });
    theme.watch();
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
        std::fs::create_dir_all(&hooks).unwrap();
        in_place(text);
    });
    seen("an edit in place", &in_place);
    seen("a replaced file", &replaced);
    seen("an edit of the replaced file", &in_place);
    std::fs::write(root.join("b/ardia/hooks.json"), "{}").unwrap();
    match setup {
        "linked folder" => {
            seen("a folder link to another folder", &|_| {
                relink(&root.join("b/ardia"), &hooks);
            });
            seen("an edit in the other folder", &in_place);
        }
        "linked file" => {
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
            seen("a folder made again", &|text| {
                std::fs::remove_dir_all(&hooks).unwrap();
                std::fs::create_dir(&hooks).unwrap();
                in_place(text);
            });
            seen("an edit in the folder made again", &in_place);
        }
    }
    theme.stop();
}
