use std::time::Duration;

use ardia_state::automation_rules::Approvals;

use super::*;

struct Folders {
    _root: tempfile::TempDir,
    earlier: Vec<PathBuf>,
    today: PathBuf,
}

fn folders() -> Folders {
    let root = tempfile::tempdir().unwrap();
    let at = |name: &str| root.path().join(name);
    Folders {
        earlier: vec![at("Local/Ardia WebUI/config"), at("Roaming/Ardia")],
        today: at("home/.config/ardia"),
        _root: root,
    }
}

fn write(folder: &Path, name: &str, body: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn read(folder: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(folder.join(name)).ok()
}

fn everything_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(at) = open.pop() {
        for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let path = entry.path();
            match path.is_dir() {
                true => open.push(path),
                false => found.push(
                    path.strip_prefix(folder)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                ),
            }
        }
    }
    found.sort();
    found
}

fn hooks(list: &[&str]) -> String {
    format!(r#"{{"hooks":[{}]}}"#, list.join(","))
}

const ROUTE: &str =
    r#"{"name":"work","on":"link.opening","match":"*://*.corp.com/*","route":{"profile":"Work"}}"#;
const CANCEL: &str =
    r#"{"name":"block","on":"tab.opening","match":"*://ads.example/*","cancel":true}"#;
const PROGRAM_ANSWER: &str = r#"{"name":"ask","on":"tab.opening","run":["C:/bin/ask.exe"]}"#;
const ADDRESS_BAR: &str =
    r#"{"name":"jira","omnibox":{"title":"Jira","keyword":"j"},"run":["C:/bin/jira.exe"]}"#;
const EVENT_PROGRAM: &str = r#"{"name":"log","on":"tab.opened","run":["C:/bin/log.exe"]}"#;
const EVENT_COMMAND: &str = r#"{"name":"bar","on":"tab.opened","command":"toggleSidebar"}"#;
const SCHEDULED: &str = r#"{"name":"tick","every":"30m","run":["C:/bin/tick.exe"]}"#;

#[test]
fn files_written_by_hand_come_over_and_nothing_else_does() {
    let at = folders();
    let earlier = &at.earlier[1];
    write(earlier, "config.json", r#"{"theme":"nord"}"#);
    write(earlier, "hooks.json", &hooks(&[ROUTE, CANCEL]));
    write(earlier, "themes/nord.json", "{}");
    for other in [
        "themes/Not A Theme.json",
        "themes/notes.txt",
        "config.schema.json",
        "plugins/tool/plugin.json",
        "private.txt",
    ] {
        write(earlier, other, "stays");
    }
    let before = everything_in(earlier);
    let copied = bring_over(&at.earlier, &at.today);
    assert_eq!(copied, ["themes/nord.json", "hooks.json", "config.json"]);
    let now = everything_in(&at.today);
    assert_eq!(now, ["config.json", "hooks.json", "themes/nord.json"]);
    for name in &now {
        assert_eq!(read(&at.today, name), read(earlier, name), "{name}");
    }
    assert_eq!(everything_in(earlier), before);
    assert!(bring_over(&at.earlier, &at.today).is_empty());
}

#[test]
fn a_file_that_is_there_already_is_never_replaced() {
    for own in ["config.json", "hooks.json", "themes/nord.json"] {
        let at = folders();
        write(&at.earlier[0], "config.json", r#"{"theme":"nord"}"#);
        write(&at.earlier[0], "hooks.json", &hooks(&[ROUTE]));
        write(&at.earlier[0], "themes/nord.json", "{}");
        write(&at.today, own, "mine");
        let copied = bring_over(&at.earlier, &at.today);
        assert_eq!(copied.len(), 2, "{own}");
        assert!(!copied.iter().any(|name| name == own), "{own}");
        assert_eq!(read(&at.today, own).as_deref(), Some("mine"));
        assert_eq!(everything_in(&at.today).len(), 3, "{own}");
    }
}

#[test]
fn nothing_to_bring_over_makes_no_folder() {
    let at = folders();
    assert!(bring_over(&at.earlier, &at.today).is_empty());
    std::fs::create_dir_all(at.earlier[0].join("themes")).unwrap();
    assert!(bring_over(&at.earlier, &at.today).is_empty());
    assert!(bring_over(&[], &at.today).is_empty());
    assert!(!at.today.exists());
}

#[test]
fn the_file_changed_last_wins_and_the_later_version_on_a_tie() {
    let now = SystemTime::now();
    let older = now - Duration::from_secs(3600);
    for (web, first, wins) in [
        (now, older, "web-based"),
        (older, now, "first"),
        (now, now, "web-based"),
    ] {
        let at = folders();
        for (folder, body, changed) in [
            (&at.earlier[0], "web-based", web),
            (&at.earlier[1], "first", first),
        ] {
            write(folder, "config.json", body);
            let file = std::fs::File::options()
                .write(true)
                .open(folder.join("config.json"))
                .unwrap();
            file.set_modified(changed).unwrap();
        }
        bring_over(&at.earlier, &at.today);
        assert_eq!(read(&at.today, "config.json").as_deref(), Some(wins));
    }
}

#[test]
fn hooks_come_over_only_when_none_would_start_something_without_asking() {
    let asks: [&[&str]; 5] = [
        &[ROUTE],
        &[CANCEL],
        &[PROGRAM_ANSWER],
        &[ADDRESS_BAR],
        &[ROUTE, CANCEL, PROGRAM_ANSWER, ADDRESS_BAR],
    ];
    let starts: [&[&str]; 5] = [
        &[EVENT_PROGRAM],
        &[EVENT_COMMAND],
        &[SCHEDULED],
        &[ROUTE, EVENT_PROGRAM],
        &[SCHEDULED, CANCEL, PROGRAM_ANSWER],
    ];
    let both = asks.map(|list| (list, true)).into_iter();
    for (list, comes) in both.chain(starts.map(|list| (list, false))) {
        let at = folders();
        let text = hooks(list);
        assert_eq!(parse_hooks_text(&text).problems, Vec::<String>::new());
        write(&at.earlier[0], "hooks.json", &text);
        write(&at.earlier[0], "config.json", "{}");
        let copied = bring_over(&at.earlier, &at.today);
        assert_eq!(copied.contains(&"hooks.json".to_owned()), comes, "{text}");
        assert_eq!(read(&at.today, "hooks.json").is_some(), comes, "{text}");
        assert!(copied.contains(&"config.json".to_owned()), "{text}");
        assert_eq!(read(&at.earlier[0], "hooks.json"), Some(text));
    }
}

#[test]
fn hooks_that_cannot_be_checked_stay_behind() {
    let too_large = format!("{}{}", hooks(&[ROUTE]), " ".repeat(1 << 20));
    for text in [
        "not json",
        r#"{"hooks":"none"}"#,
        r#"{"hooks":[{"name":"x","on":"tab.opening","unknown":1}]}"#,
        &too_large,
    ] {
        let at = folders();
        write(&at.earlier[0], "hooks.json", text);
        assert!(bring_over(&at.earlier, &at.today).is_empty());
        assert!(!at.today.exists());
    }
}

#[test]
fn a_copied_rule_waits_for_approval_like_a_new_one() {
    let at = folders();
    let list = [ROUTE, PROGRAM_ANSWER, ADDRESS_BAR];
    write(&at.earlier[0], "hooks.json", &hooks(&list));
    bring_over(&at.earlier, &at.today);
    let copied = parse_hooks_text(&read(&at.today, "hooks.json").unwrap()).hooks;
    let rules: Vec<_> = copied.iter().filter_map(approval_for).collect();
    assert_eq!(rules.len(), list.len());
    let mut approvals = Approvals::default();
    assert_eq!(approvals.pending(&rules).len(), list.len());
    approvals.approve(rules[0].clone(), 1.0);
    assert_eq!(approvals.pending(&rules).len(), list.len() - 1);
}

#[test]
fn only_the_first_start_of_an_everyday_ardia_counts() {
    let data = tempfile::tempdir().unwrap();
    let args = ["ardia".into(), "--data-dir".into(), data.path().into()];
    let crate::cli::CliOutcome::Run(parsed) = crate::cli::parse(args, &|_| None) else {
        panic!("a normal start");
    };
    let config = |scratch, data_dir_from_env| LaunchConfig {
        scratch,
        data_dir_from_env,
        ..(*parsed).clone()
    };
    let claim = || match crate::instance::claim(data.path()).unwrap() {
        crate::instance::Claim::Ours(lock) => lock,
        crate::instance::Claim::Taken { .. } => panic!("nothing else runs"),
    };
    std::fs::write(data.path().join(crate::instance::LOCK_FILE), "").unwrap();
    let first = claim();
    assert!(is_first_start(&config(false, false), &first));
    assert!(
        !is_first_start(&config(true, false), &first),
        "a test folder"
    );
    assert!(
        !is_first_start(&config(false, true), &first),
        "a named folder"
    );
    drop(first);
    assert!(
        !is_first_start(&config(false, false), &claim()),
        "it was used"
    );
    std::fs::remove_file(data.path().join(crate::instance::LOCK_FILE)).unwrap();
    assert!(is_first_start(&config(false, false), &claim()));
}

#[cfg(unix)]
#[test]
fn links_are_never_followed() {
    let at = folders();
    let outside = tempfile::tempdir().unwrap();
    for name in ["config.json", "hooks.json", "themes/nord.json"] {
        write(outside.path(), name, "{}");
    }
    let link = |from: &str, to: PathBuf| {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(outside.path().join(from), to).unwrap();
    };
    for name in ["config.json", "hooks.json", "themes"] {
        link(name, at.earlier[0].join(name));
    }
    link("", at.earlier[1].clone());
    assert!(bring_over(&at.earlier, &at.today).is_empty());
    assert!(!at.today.exists());
}

#[cfg(unix)]
#[test]
fn a_linked_themes_folder_never_hides_the_real_one() {
    let at = folders();
    write(&at.earlier[1], "themes/nord.json", "real");
    let older = SystemTime::now() - Duration::from_secs(3600);
    let real = std::fs::File::options()
        .write(true)
        .open(at.earlier[1].join("themes/nord.json"))
        .unwrap();
    real.set_modified(older).unwrap();
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "nord.json", "linked");
    std::fs::create_dir_all(&at.earlier[0]).unwrap();
    std::os::unix::fs::symlink(outside.path(), at.earlier[0].join("themes")).unwrap();
    assert_eq!(bring_over(&at.earlier, &at.today), ["themes/nord.json"]);
    assert_eq!(read(&at.today, "themes/nord.json").as_deref(), Some("real"));
}
