use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use ardia_ui::import::QuietPart;
use parking_lot::Mutex;

use super::*;
use crate::import_readers::dia_tabs;
use crate::import_readers::pulse;
use crate::import_run::read::patience::{HISTORY, Hand, KEY, NO_ANSWER};
use crate::import_run::read::read_parts;

const FILE_KINDS: [&str; 7] = [
    "bookmarks",
    "history",
    "tabs",
    "passwords",
    "cookies",
    "autofill",
    "extensions",
];

pub(crate) struct Case {
    name: &'static str,
    plan: ImportPlan,
}

pub(crate) fn case(
    name: &'static str,
    home: &Path,
    folder: &str,
    id: &str,
    kinds: &[&'static str],
    more: &[&'static str],
) -> Case {
    Case {
        name,
        plan: ImportPlan {
            source_id: name.into(),
            source_name: name.into(),
            profiles: vec![ImportBrowserProfile {
                id: id.into(),
                name: "Personal".into(),
                path: home.join(folder).join(id).display().to_string(),
                is_default: true,
                ..ImportBrowserProfile::default()
            }],
            kinds: kinds
                .iter()
                .chain(more)
                .map(|kind| (*kind).to_owned())
                .collect(),
            ..ImportPlan::default()
        },
    }
}

fn every_family(home: &Path) -> Vec<Case> {
    let support = "Library/Application Support";
    let zen = crate::import::definition("zen").unwrap();
    let zen_folder = fixture("home").join(support).join("zen");
    let zen_profile = crate::import::firefox_profiles(zen, &zen_folder)
        .into_iter()
        .find(|profile| profile.is_default)
        .map(|profile| {
            let path = Path::new(&profile.path).strip_prefix(&zen_folder).unwrap();
            path.display().to_string()
        })
        .unwrap();
    let sidebar = ["spaces", "pinnedTabs", "favorites"];
    let mut bookmarks_file = case("html", home, "", "", &["bookmarks"], &[]);
    bookmarks_file.plan.profiles.clear();
    bookmarks_file.plan.file = Some(home.join("bookmarks.html").display().to_string());
    vec![
        case(
            "chrome",
            home,
            &format!("{support}/Google/Chrome"),
            "Default",
            &FILE_KINDS,
            &[],
        ),
        case(
            "arc",
            home,
            &format!("{support}/Arc/User Data"),
            "Default",
            &FILE_KINDS,
            &["spaces", "pinnedTabs", "favorites", "linkRules", "archive"],
        ),
        case(
            "dia",
            home,
            &format!("{support}/Dia/User Data"),
            "Default",
            &FILE_KINDS,
            &["pinnedTabs"],
        ),
        case(
            "firefox",
            home,
            &format!("{support}/Firefox/Profiles"),
            "abcd1234.default-release",
            &FILE_KINDS[..5],
            &[],
        ),
        case(
            "zen",
            home,
            &format!("{support}/zen"),
            &zen_profile,
            &FILE_KINDS[..5],
            &sidebar,
        ),
        bookmarks_file,
    ]
}

pub(crate) fn copied_home(root: &Path) -> PathBuf {
    let home = root.join("home");
    crate::import_readers::copy_tree(&fixture("home"), &home);
    std::fs::write(
        home.join("bookmarks.html"),
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<DL><p><DT><A HREF=\"https://a.example/\">A</A></DL>",
    )
    .unwrap();
    home
}

fn dia_answer() -> Option<Result<DiaTabsResult, String>> {
    let windows: Vec<dia_tabs::ScriptWindow> =
        serde_json::from_slice(&std::fs::read(fixture("dia/applescript-windows.json")).unwrap())
            .unwrap();
    Some(Ok(dia_tabs::build(&windows)))
}

pub(crate) fn read_by_hand(plan: &ImportPlan, home: &Path, waits: Waits) -> Vec<ReadProfile> {
    let cancel = AtomicBool::new(false);
    let patience = Patience::new(&cancel, waits, &|_| {});
    let key = (family(plan) != Family::Firefox).then(chrome_fixture_key);
    let asks = plan.source_id == "dia";
    read_parts(plan, Some(home), key, asks, &dia_answer, &patience).unwrap()
}

fn many<T>(found: &Option<Result<Vec<T>, String>>) -> Option<Result<usize, String>> {
    found
        .as_ref()
        .map(|found| found.as_ref().map(Vec::len).map_err(Clone::clone))
}

fn brought(read: &ReadProfile) -> Vec<(&'static str, Option<Result<usize, String>>)> {
    let bookmarks = read.bookmarks.as_ref().map(|found| {
        found
            .as_ref()
            .map(BookmarkNode::link_count)
            .map_err(Clone::clone)
    });
    let autofill = read.autofill.as_ref().map(|found| {
        found
            .as_ref()
            .map(|(addresses, cards)| addresses.len() + cards.len())
            .map_err(Clone::clone)
    });
    let rules = read.arc_routing.as_ref().map(|found| {
        found
            .as_ref()
            .map(|found| found.rules.len())
            .map_err(Clone::clone)
    });
    let archive = read.arc_archive.as_ref().map(|found| {
        found
            .as_ref()
            .map(|found| found.tabs.len())
            .map_err(Clone::clone)
    });
    vec![
        ("bookmarks", bookmarks),
        ("history", many(&read.history)),
        ("tabs", many(&read.tabs).or(many(&read.spaces))),
        ("spaces", many(&read.spaces)),
        ("pinnedTabs", many(&read.spaces).or(many(&read.tabs))),
        ("favorites", many(&read.favorites)),
        ("passwords", many(&read.passwords)),
        ("cookies", many(&read.cookies)),
        ("autofill", autofill),
        ("linkRules", rules),
        ("archive", archive),
        ("extensions", read.extensions.as_ref().map(|e| Ok(e.len()))),
    ]
}

fn whole(read: &[ReadProfile]) -> String {
    read.iter()
        .map(|read| {
            format!(
                "{} {:?} icons {} cached {} engine {:?} notes {:?} refused {:?} unanswered {:?}\n",
                read.name,
                brought(read),
                read.favicons.len(),
                read.arc_cached_icons,
                read.search_engine.is_some(),
                read.notes,
                read.refused,
                read.unanswered,
            )
        })
        .collect()
}

fn titles(plan: &ImportPlan, home: &Path) -> Vec<&'static str> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let noted = Arc::clone(&seen);
    let waits = Hand::waits(move |_, title, read| {
        noted.lock().push(title);
        read();
    });
    read_by_hand(plan, home, waits);
    let titles: std::collections::BTreeSet<_> = seen.lock().iter().copied().collect();
    titles.into_iter().collect()
}

pub(crate) fn read_only_in_timed_parts(root: &Path, case: &Case) {
    let (home, away) = (root.join("home"), root.join("away"));
    let Case { name, plan } = case;
    let expected = whole(&read_by_hand(plan, &home, Waits::Real));
    std::fs::rename(&home, &away).unwrap();
    let (here, gone) = (home.clone(), away.clone());
    let waits = Hand::waits(move |_, _, read| {
        std::fs::rename(&gone, &here).unwrap();
        read();
        std::fs::rename(&here, &gone).unwrap();
    });
    let found = whole(&read_by_hand(plan, &home, waits));
    std::fs::rename(&away, &home).unwrap();
    assert_eq!(
        found, expected,
        "{name}: something is read while no part is timed"
    );
}

pub(crate) fn each_part_fails_alone(home: &Path, case: &Case) -> Vec<&'static str> {
    let Case { name, plan } = case;
    let healthy = brought(&read_by_hand(plan, home, Waits::Real)[0]);
    let mut lost_somewhere = Vec::new();
    for stuck in titles(plan, home) {
        let waits = Hand::waits(move |hand, title, read| {
            if title == stuck {
                hand.never_answer();
            }
            read();
        });
        let mut read = read_by_hand(plan, home, waits);
        let lost = read[0].unanswered.clone();
        assert!(
            read[0].notes.iter().any(|n| n.contains("didn't answer")),
            "{name}: {stuck} isn't mentioned"
        );
        for ((kind, before), (_, after)) in healthy.iter().zip(brought(&read[0])) {
            if !wants(plan, kind) {
                continue;
            }
            if lost.contains(kind) {
                assert!(
                    !matches!(after, Some(Ok(_))),
                    "{name}: {kind} is both lost and there"
                );
            } else {
                assert_eq!(&after, before, "{name}: {stuck} took {kind} with it");
            }
        }
        for read in &mut read {
            (read.bookmarks, read.history, read.extensions) = (None, None, None);
            (read.passwords, read.cookies, read.autofill) = (None, None, None);
            read.favicons.clear();
        }
        let app = coordinator(|_| {});
        apply(&app, plan.clone(), read);
        let progress = app.import_progress().unwrap();
        for kind in &lost {
            let state = &progress.stage(kind).unwrap().state;
            assert!(
                matches!(state, StageState::Failed(_)),
                "{name}: {kind} is shown as {state:?} after {stuck} never answered"
            );
        }
        lost_somewhere.extend(lost);
    }
    lost_somewhere
}

#[test]
fn no_family_is_read_outside_a_timed_part() {
    let root = tempfile::tempdir().unwrap();
    let home = copied_home(root.path());
    let mut cases = every_family(&home);
    for mut bare in every_family(&home) {
        if let Some(profile) = bare.plan.profiles.first_mut() {
            let folder = Path::new(&profile.path).with_file_name("Bare");
            std::fs::create_dir_all(&folder).unwrap();
            profile.path = folder.display().to_string();
            profile.id = "Bare".into();
            cases.push(bare);
        }
    }
    for case in &cases {
        read_only_in_timed_parts(root.path(), case);
    }
}

#[test]
fn a_part_that_never_answers_fails_alone_whichever_it_is() {
    let root = tempfile::tempdir().unwrap();
    let home = copied_home(root.path());
    let mut lost = Vec::new();
    for case in every_family(&home) {
        lost.extend(each_part_fails_alone(&home, &case));
    }
    let more = ["spaces", "pinnedTabs", "favorites", "linkRules", "archive"];
    for kind in FILE_KINDS.iter().chain(&more) {
        assert!(lost.contains(kind), "{kind} was never stuck");
    }
}

#[test]
fn a_dia_that_cannot_be_asked_never_shows_its_tabs_as_done() {
    let cancel = AtomicBool::new(false);
    let waits = Hand::waits(|hand, title, read| {
        if ["Profiles", "Tabs"].contains(&title) {
            return hand.never_answer();
        }
        read();
    });
    let patience = Patience::new(&cancel, waits, &|_| {});
    let home = fixture("home");
    let mut dia = every_family(&home)
        .into_iter()
        .find(|case| case.name == "dia")
        .unwrap()
        .plan;
    dia.kinds = vec!["bookmarks".into(), "pinnedTabs".into()];
    let read = read_plan_patiently(&dia, Some(&home), None, &patience).unwrap();
    assert!(read[0].bookmarks.as_ref().is_some_and(Result::is_ok));
    let app = coordinator(|_| {});
    apply(&app, dia, read);
    let pinned = app.import_progress().unwrap();
    assert!(matches!(
        pinned.stage("pinnedTabs").unwrap().state,
        StageState::Failed(_)
    ));
}

fn read_with_one_stuck(family: &str, stuck: &'static str) -> Vec<ReadProfile> {
    let home = fixture("home");
    let plan = every_family(&home)
        .into_iter()
        .find(|case| case.name == family)
        .unwrap()
        .plan;
    let waits = Hand::waits(move |hand, title, read| {
        if title == stuck {
            hand.never_answer();
        }
        read();
    });
    read_by_hand(&plan, &home, waits)
}

#[test]
fn a_stuck_arc_sidebar_brings_nothing_whose_space_it_would_name() {
    let read = read_with_one_stuck("arc", "Sidebar");
    assert!(
        read[0].arc_archive.is_none(),
        "from which spaces isn't known"
    );
    assert!(
        read[0].arc_routing.is_none(),
        "for which spaces isn't known"
    );
    for kind in ["archive", "linkRules", "spaces", "tabs"] {
        assert!(read[0].unanswered.contains(&kind), "{kind}");
    }
    assert!(read[0].history.as_ref().is_some_and(Result::is_ok));
}

#[test]
fn a_dia_whose_profile_list_never_answers_brings_no_profiles_tabs() {
    let read = read_with_one_stuck("dia", "Profiles");
    let names: Vec<&str> = read.iter().map(|read| read.name.as_str()).collect();
    assert_eq!(names, ["Personal"], "a profile nobody chose came over");
    assert!(read[0].tabs.is_none(), "whose tabs these are isn't known");
    assert_eq!(read[0].unanswered, ["tabs", "pinnedTabs"]);
}

#[test]
fn a_key_nobody_unlocks_fails_what_needs_it_after_five_minutes() {
    let cancel = AtomicBool::new(false);
    let waited = Arc::new(Mutex::new(Duration::ZERO));
    let counted = Arc::clone(&waited);
    let waits = Hand::waits(move |hand, title, read| {
        if title != "Encryption key" {
            return read();
        }
        while !pulse::stopped() {
            *counted.lock() += Duration::from_secs(5);
            hand.pass(Duration::from_secs(5));
        }
    });
    let named = Mutex::new(Vec::new());
    let tell = |quiet: Option<QuietPart>| named.lock().push(quiet.map(|q| (q.title, q.key)));
    let patience = Patience::new(&cancel, waits, &tell);
    let plan = chrome_plan(&["bookmarks", "passwords", "cookies"]);
    let read = read_plan_patiently(&plan, None, None, &patience).unwrap();
    assert!(read[0].bookmarks.as_ref().is_some_and(Result::is_ok));
    let failed = Some(Err(NO_ANSWER.to_owned()));
    assert_eq!(many(&read[0].passwords), failed);
    assert_eq!(many(&read[0].cookies), failed);
    assert!(*waited.lock() >= Duration::from_secs(300));
    assert_eq!(*named.lock(), [Some(("Encryption key", true)), None]);
}

#[test]
fn a_slow_read_that_keeps_going_is_never_given_up_on() {
    let waits = Hand::waits(|hand, title, read| {
        if title == "History" {
            for _ in 0..40 {
                pulse::beat();
                hand.pass(Duration::from_secs(8));
            }
            assert!(!pulse::stopped(), "given up on while it kept going");
        }
        read();
    });
    let cancel = AtomicBool::new(false);
    let named = Mutex::new(Vec::new());
    let tell = |quiet: Option<QuietPart>| named.lock().push(quiet);
    let patience = Patience::new(&cancel, waits, &tell);
    let plan = chrome_plan(&["bookmarks", "history"]);
    let read = read_plan_patiently(&plan, None, None, &patience).unwrap();
    assert!(read[0].history.as_ref().is_some_and(Result::is_ok));
    assert!(read[0].unanswered.is_empty() && read[0].notes.is_empty());
    assert!(named.lock().is_empty(), "a read that moves isn't named");
}

#[test]
fn a_dead_drive_with_many_profiles_ends_in_a_few_minutes() {
    let waited = Arc::new(Mutex::new(Duration::ZERO));
    let counted = Arc::clone(&waited);
    let waits = Hand::waits(move |hand, _, _| {
        while !pulse::stopped() {
            *counted.lock() += Duration::from_secs(1);
            hand.pass(Duration::from_secs(1));
        }
    });
    let mut plan = chrome_plan(&FILE_KINDS);
    let profile = plan.profiles[0].clone();
    plan.profiles = vec![profile; 3];
    let read = read_by_hand(&plan, Path::new("nowhere"), waits);
    assert_eq!(read.len(), 3);
    for read in &read {
        assert_eq!(read.unanswered.len(), FILE_KINDS.len());
    }
    let waited = *waited.lock();
    assert!(waited < Duration::from_secs(240), "{waited:?}");
}

#[test]
fn a_late_answer_is_dropped_with_everything_the_read_held() {
    let (release, released) = channel::<()>();
    let released = Mutex::new(released);
    let waits = Hand::waits(move |hand, _, read| {
        hand.never_answer();
        let _ = released.lock().recv();
        read();
    });
    let cancel = AtomicBool::new(false);
    let patience = Patience::new(&cancel, waits, &|_| {});
    let key = Arc::new(());
    let held = Arc::clone(&key);
    let (ran, late) = channel();
    let answer = patience.part(&HISTORY, move |stop| {
        let _ = ran.send(stop.load(Ordering::Acquire));
        held
    });
    assert!(answer.is_none());
    assert_eq!(Arc::strong_count(&key), 2, "the stuck read still holds it");
    release.send(()).unwrap();
    assert!(late.recv().unwrap(), "a late read is told to stop");
    let deadline = Instant::now() + Duration::from_secs(10);
    while Arc::strong_count(&key) > 1 {
        assert!(Instant::now() < deadline, "the late read keeps its key");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_part_counts_under_the_consent_the_import_started_with() {
    let started = crate::telemetry::test_client::start_isolated(true);
    let consent = ardia_telemetry::consent_now();
    assert!(consent.is_some());
    ardia_telemetry::counts::take(consent.as_ref());
    let cancel = AtomicBool::new(false);
    let waits = Hand::waits(|hand, title, read| {
        if title == "History" {
            hand.never_answer();
        }
        read();
    });
    let patience = Patience::new(&cancel, waits, &|_| {});
    let inside = ardia_telemetry::counts::counting_under(consent.clone(), || {
        assert!(patience.part(&HISTORY, |_| ()).is_none());
        patience.part(&KEY, |_| crate::counted::token())
    });
    assert_eq!(inside, Some(consent.clone()));
    assert_eq!(counted(consent.as_ref(), "import_parts_unanswered"), 1);
    drop(started);
}

fn until(app: &AppCoordinator, what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        app.pump();
        app.poll_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn app_that_takes_bookmarks() -> Arc<AppCoordinator> {
    coordinator(|engine| {
        engine.set_service_handler("ac_history_import", |_, _| Ok(json!({ "ok": true })));
        engine.set_service_handler("ac_bookmarks_apply", |_, _| Ok(json!({ "skipped": 0 })));
    })
}

#[test]
fn the_window_names_the_quiet_part_and_the_import_still_ends() {
    let _serial = crate::telemetry::test_client::serial();
    let app = app_that_takes_bookmarks();
    let (seen, was_seen) = channel::<()>();
    let was_seen = Mutex::new(was_seen);
    let waits = Hand::waits(move |hand, title, read| {
        if title == "History" {
            hand.pass(Duration::from_secs(10));
            let _ = was_seen.lock().recv();
            hand.never_answer();
        }
        read();
    });
    run_locked(
        &app,
        chrome_plan(&["bookmarks", "history"]),
        Vec::new(),
        waits,
    );
    until(&app, "the quiet part", || {
        app.import_progress().unwrap().quiet.is_some()
    });
    let progress = app.import_progress().unwrap();
    assert_eq!(progress.quiet.unwrap().title, "History");
    assert!(!progress.finished);
    seen.send(()).unwrap();
    until(&app, "the end", || app.import_progress().unwrap().finished);
    let progress = app.import_progress().unwrap();
    assert_eq!(progress.quiet, None);
    assert!(matches!(
        progress.stage("history").unwrap().state,
        StageState::Failed(_)
    ));
    let bookmarks = progress.stage("bookmarks").unwrap();
    assert_eq!(bookmarks.state, StageState::Done);
    assert!(bookmarks.done > 0);
}

#[test]
fn a_cancelled_stuck_import_ends_at_once_and_never_touches_the_next_one() {
    let _serial = crate::telemetry::test_client::serial();
    let app = app_that_takes_bookmarks();
    let (stuck, is_stuck) = channel();
    let (release, released) = channel::<()>();
    let (finished, has_finished) = channel();
    let released = Mutex::new(released);
    let waits = Hand::waits(move |_, title, read| {
        if title == "Bookmarks" {
            let _ = stuck.send(());
            let _ = released.lock().recv();
            read();
            let _ = finished.send(());
        } else {
            read();
        }
    });
    let plan = chrome_plan(&["bookmarks"]);
    run_locked(&app, plan.clone(), Vec::new(), waits);
    is_stuck.recv().unwrap();
    app.abort_import();
    let cancelled = app.import_progress().unwrap();
    assert!(cancelled.finished && cancelled.error.is_some());

    run_locked(&app, plan, Vec::new(), Waits::Real);
    until(&app, "the second import", || {
        app.import_progress().unwrap().finished
    });
    let second = app.import_progress().unwrap();
    assert!(second.run > cancelled.run && second.succeeded());
    assert_eq!(second.stage("bookmarks").unwrap().state, StageState::Done);

    let before = Arc::clone(&app.store().snapshot().bookmarks);
    release.send(()).unwrap();
    has_finished.recv().unwrap();
    for _ in 0..20 {
        app.pump();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(app.import_progress().unwrap(), second);
    assert!(Arc::ptr_eq(&app.store().snapshot().bookmarks, &before));
}

#[test]
fn a_part_nobody_asked_for_never_counts_as_unanswered() {
    let home = fixture("home");
    let kinds = [
        "bookmarks",
        "history",
        "favorites",
        "tabs",
        "pinnedTabs",
        "archive",
    ];
    for (family, stuck, asked_by) in [
        (
            "arc",
            "Profiles",
            &["favorites", "tabs", "pinnedTabs", "archive"][..],
        ),
        (
            "arc",
            "Sidebar",
            &["favorites", "tabs", "pinnedTabs", "archive"],
        ),
        ("dia", "Profiles", &["tabs", "pinnedTabs"]),
        ("dia", "Tabs", &["tabs", "pinnedTabs"]),
    ] {
        for kind in kinds {
            let mut cases = every_family(&home).into_iter();
            let mut plan = cases.find(|case| case.name == family).unwrap().plan;
            plan.kinds = vec![kind.into()];
            let cancel = AtomicBool::new(false);
            let looked = Arc::new(AtomicBool::new(false));
            let seen = looked.clone();
            let waits = Hand::waits(move |hand, title, read| {
                if title == stuck {
                    seen.store(true, Ordering::Release);
                    return hand.never_answer();
                }
                read();
            });
            let patience = Patience::new(&cancel, waits, &|_| {});
            let read = read_plan_patiently(&plan, Some(&home), None, &patience).unwrap();
            let asked = asked_by.contains(&kind) && looked.load(Ordering::Acquire);
            let case = format!("{family} {stuck} {kind} {:?}", read[0].notes);
            let unanswered = |note: &String| note.contains("didn't answer in time");
            assert_eq!(read[0].notes.iter().any(unanswered), asked, "{case}");
            if family == "dia" && !asked_by.contains(&kind) {
                assert!(!looked.load(Ordering::Acquire), "{case}");
            }
        }
    }
}

#[test]
fn dias_tabs_are_asked_for_only_when_picked_and_the_app_is_there() {
    let home = fixture("home");
    let mut plan = every_family(&home)
        .into_iter()
        .find(|case| case.name == "dia")
        .unwrap()
        .plan;
    for kind in ["bookmarks", "history", "favorites", "tabs", "pinnedTabs"] {
        plan.kinds = vec![kind.into()];
        for present in [true, false] {
            let asked = std::cell::Cell::new(false);
            let reader = || {
                asked.set(true);
                None
            };
            let cancel = AtomicBool::new(false);
            let read = read_plan_reading(&plan, Some(&home), &cancel, None, present, &reader);
            let case = format!("{kind} {present} {:?}", read.unwrap()[0].notes);
            let tabs = ["tabs", "pinnedTabs"].contains(&kind);
            assert_eq!(asked.get(), tabs && present, "{case}");
        }
    }
}
