use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{load, note, saved_by, taskbar};
use crate::app_icon_choice::{current, set, shown};

fn launch_in(dir: &std::path::Path) {
    let (loaded, wait) = std::sync::mpsc::channel();
    load(Some(dir.to_owned()), move |_| loaded.send(()).unwrap());
    wait.recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
}

fn saved_in(dir: &std::path::Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(dir.join(super::CHOICE_FILE)).unwrap()).unwrap()
}

#[test]
fn a_pick_is_checked_at_once_saved_and_read_back_on_the_next_launch() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let data = tempfile::tempdir().unwrap();
    launch_in(data.path());
    assert_eq!(current(), "default");

    set("midnight", true);
    set("plum-flat", true);
    assert_eq!(current(), "plum-flat");
    let settle_by = std::time::Instant::now() + std::time::Duration::from_secs(10);
    assert_eq!(saved_by(settle_by), state::settled::Settled::DONE);
    assert_eq!(
        saved_in(data.path()),
        serde_json::json!({ "icon": "plum-flat" })
    );

    super::forget();
    assert_eq!(current(), "default");
    launch_in(data.path());
    assert_eq!(current(), "plum-flat");

    set("not-an-icon", true);
    assert_eq!(current(), "plum-flat");
    assert!(super::window_icon("default").is_none());
    let icon = super::window_icon("plum-flat").unwrap();
    assert_eq!((icon.width(), icon.height()), (128, 128));
}

#[test]
fn a_save_held_at_its_rename_keeps_saved_by_waiting_until_it_lands() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let data = tempfile::tempdir().unwrap();
    launch_in(data.path());
    let (reached, resume) = state::persistence::pause_next_rename_in(data.path());
    set("ocean", true);
    reached
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the icon save reached its rename");
    let staged = std::fs::read_dir(data.path())
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".app-icon.json.")
        });
    assert!(staged, "the held write is the icon's");
    let held = saved_by(std::time::Instant::now() + std::time::Duration::from_millis(50));
    assert!(!held.finished);
    assert!(!data.path().join(super::CHOICE_FILE).exists());

    resume.send(()).unwrap();
    let settle_by = std::time::Instant::now() + std::time::Duration::from_secs(10);
    assert_eq!(saved_by(settle_by), state::settled::Settled::DONE);
    assert_eq!(
        saved_in(data.path()),
        serde_json::json!({ "icon": "ocean" })
    );
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ends {
    Saved,
    Refused,
    Crashed,
}

#[derive(Clone, Copy, Debug)]
struct Pick {
    ends: Ends,
    next_comes_meanwhile: bool,
}

const PICKS: [&str; 3] = ["ocean", "midnight", "noir"];

fn pick_in_turn(
    picks: &Arc<[Pick]>,
    at: usize,
    writes: &Arc<super::Writes>,
    ended: &Arc<AtomicUsize>,
) {
    let pick = picks[at];
    let (later, kept, counted) = (Arc::clone(picks), Arc::clone(writes), Arc::clone(ended));
    *super::held(&writes.after_write) = Some(Box::new(move || {
        counted.store(at + 1, Ordering::Relaxed);
        if pick.next_comes_meanwhile {
            pick_in_turn(&later, at + 1, &kept, &counted);
        }
        if pick.ends == Ends::Crashed {
            std::panic::resume_unwind(Box::new("told to crash"));
        }
        pick.ends == Ends::Saved
    }));
    assert!(super::save(PICKS[at]));
}

fn every_order_of_picks() -> Vec<Vec<Pick>> {
    let longer = |before: &[Vec<Pick>], arrivals: &[bool]| {
        let mut orders = Vec::new();
        for order in before {
            for ends in [Ends::Saved, Ends::Refused, Ends::Crashed] {
                for &next_comes_meanwhile in arrivals {
                    let pick = Pick {
                        ends,
                        next_comes_meanwhile,
                    };
                    orders.push([order.as_slice(), &[pick]].concat());
                }
            }
        }
        orders
    };
    let mut before = vec![Vec::new()];
    let mut all = Vec::new();
    for _ in PICKS {
        all.extend(longer(&before, &[false]));
        before = longer(&before, &[true, false]);
    }
    all
}

#[test]
fn every_order_of_three_picks_that_save_fail_or_crash_ends_and_never_holds_up_a_quit() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let data = tempfile::tempdir().unwrap();
    launch_in(data.path());
    let writes = super::STORE.with(|store| Arc::clone(&store.writes));
    let orders = every_order_of_picks();
    assert_eq!(orders.len(), 3 + 6 * 3 + 6 * 6 * 3);
    for picks in orders {
        let picks: Arc<[Pick]> = picks.into();
        let ended = Arc::new(AtomicUsize::new(0));
        let mut at = 0;
        while at < picks.len() {
            pick_in_turn(&picks, at, &writes, &ended);
            let quit = saved_by(std::time::Instant::now() + std::time::Duration::from_secs(10));
            assert!(quit.finished, "a quit waits: {picks:?}");
            let last = ended.load(Ordering::Relaxed);
            assert!(last > at, "a pick wasn't saved: {picks:?}");
            assert_eq!(quit.succeeded, picks[last - 1].ends == Ends::Saved);
            assert_eq!(
                saved_in(data.path()),
                serde_json::json!({ "icon": PICKS[last - 1] })
            );
            at = last;
        }
    }
}

#[test]
fn the_window_icon_is_prepared_off_the_ui_thread_and_skipped_once_the_desktop_refuses_it() {
    use super::Step;
    let _scope = crate::control_scope::ControlScope::isolated();
    let data = tempfile::tempdir().unwrap();
    launch_in(data.path());
    assert!(matches!(super::next_step(shown()), Step::Nothing));
    assert_eq!(note(), None);

    set("noir-flat", true);
    assert!(matches!(
        super::next_step(shown()),
        Step::Prepare("noir-flat")
    ));
    let (ready, wait) = std::sync::mpsc::channel();
    super::prepare("noir-flat", move || ready.send(()).unwrap());
    assert!(matches!(
        super::next_step(shown()),
        Step::Nothing | Step::Apply(_)
    ));
    wait.recv_timeout(std::time::Duration::from_secs(10))
        .unwrap();
    match super::next_step(shown()) {
        Step::Apply(Some(icon)) => {
            assert_eq!((icon.image.width(), icon.image.height()), (128, 128));
            assert_eq!(
                icon.taskbar,
                ::platform::OsKind::current()
                    .is_windows()
                    .then(|| data.path().join(taskbar::file_name("noir-flat")))
            );
        }
        other => panic!("the prepared icon applies, not {other:?}"),
    }
    assert!(!super::record(shown(), Some(true)));
    assert!(matches!(super::next_step(shown()), Step::Nothing));
    assert_eq!(note(), None);

    set("default", true);
    assert!(matches!(super::next_step(shown()), Step::Apply(None)));
    assert!(super::record(shown(), Some(false)));
    assert_eq!(
        note(),
        Some("Ardia can't change its window icon on this desktop yet.")
    );
    set("mono-flat", true);
    assert!(matches!(super::next_step(shown()), Step::Nothing));
}

#[test]
fn a_taskbar_icon_that_failed_to_save_is_written_again_the_next_time_it_is_picked() {
    use super::{PreparedIcon, Step};
    let _scope = crate::control_scope::ControlScope::isolated();
    let data = tempfile::tempdir().unwrap();
    launch_in(data.path());
    let image = Arc::new(image::RgbaImage::new(4, 4));
    set("daylight", true);
    super::hold_prepared(
        "daylight",
        PreparedIcon {
            image: Arc::clone(&image),
            taskbar: None,
            taskbar_failed: true,
        },
    );
    match super::next_step(shown()) {
        Step::Apply(Some(icon)) => assert!(icon.taskbar.is_none()),
        other => panic!("the window icon still applies at once, not {other:?}"),
    }
    assert!(!super::record(shown(), Some(true)));
    assert!(matches!(super::next_step(shown()), Step::Nothing));

    set("default", true);
    assert!(matches!(super::next_step(shown()), Step::Apply(None)));
    assert!(!super::record(shown(), Some(true)));
    set("daylight", true);
    assert!(
        matches!(super::next_step(shown()), Step::Prepare("daylight")),
        "picking it again retries the taskbar file"
    );

    super::hold_prepared(
        "midnight-flat",
        PreparedIcon {
            image,
            taskbar: None,
            taskbar_failed: false,
        },
    );
    set("midnight-flat", true);
    assert!(matches!(super::next_step(shown()), Step::Apply(Some(_))));
    set("default", true);
    assert!(!super::record(shown(), Some(true)));
    set("midnight-flat", true);
    assert!(
        matches!(super::next_step(shown()), Step::Apply(Some(_))),
        "a complete icon stays prepared"
    );
}

#[test]
fn a_picked_icon_is_saved_as_a_taskbar_icon_file_beside_the_choice() {
    let data = tempfile::tempdir().unwrap();
    let dir = state::persistence::DataDir::new(data.path());
    let file = taskbar::write(&dir, "ocean").unwrap();
    assert_eq!(file, data.path().join("app-icon-ocean.ico"));
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(&bytes[..4], &[0, 0, 1, 0]);
    assert!(taskbar::write(&dir, "default").is_none());
    assert!(!data.path().join("app-icon-default.ico").exists());
}

#[test]
fn windows_shortcut_matching_and_default_icon_resolution_cover_all_install_shapes() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("Ardia.exe");
    std::fs::write(&exe, b"exe").unwrap();
    assert_eq!(taskbar::default_icon_for(&exe), exe);

    let bundled = dir.path().join("Ardia.ico");
    std::fs::write(&bundled, b"ico").unwrap();
    assert_eq!(taskbar::default_icon_for(&exe), bundled);

    assert!(taskbar::same_path_icase(
        r"\\?\C:\Users\Me\AppData\Local\Ardia\app-icon-midnight-flat.ico",
        r"c:/users/me/appdata/local/ardia/app-icon-midnight-flat.ico"
    ));
    assert!(!taskbar::same_path_icase(
        r"C:\Ardia\Ardia.ico",
        r"C:\Ardia\app-icon-midnight-flat.ico"
    ));

    let expected_exe = std::path::Path::new(r"C:\Users\Me\AppData\Local\Programs\Ardia\Ardia.exe");
    assert!(taskbar::shortcut_matches(
        Some("ardia.browser"),
        None,
        "Ardia.Browser",
        expected_exe
    ));
    assert!(!taskbar::shortcut_matches(
        Some("Other.Browser"),
        Some(expected_exe),
        "Ardia.Browser",
        expected_exe
    ));
    assert!(taskbar::shortcut_matches(
        None,
        Some(std::path::Path::new(
            r"c:\users\me\appdata\local\programs\ardia\ardia.exe"
        )),
        "Ardia.Browser",
        expected_exe
    ));
    assert!(!taskbar::shortcut_matches(
        None,
        Some(std::path::Path::new(r"C:\Other\Other.exe")),
        "Ardia.Browser",
        expected_exe
    ));

    let dirs = taskbar::shortcut_dirs_from(
        Some(std::path::PathBuf::from("programs")),
        Some(std::path::PathBuf::from("roaming")),
        Some(std::path::PathBuf::from("desktop")),
    );
    assert_eq!(dirs.len(), 3);
    assert_eq!(dirs[0], std::path::PathBuf::from("programs"));
    assert_eq!(
        dirs[1],
        std::path::PathBuf::from("roaming")
            .join("Microsoft")
            .join("Internet Explorer")
            .join("Quick Launch")
            .join("User Pinned")
            .join("TaskBar")
    );
    assert_eq!(dirs[2], std::path::PathBuf::from("desktop"));
}
