use std::time::Instant;

use super::crash::{
    Outcome, Scenario, Step, crash_everywhere, crash_everywhere_with, fail_everywhere,
};
use super::legacy_driver::LegacyDriver;
use super::store_driver::StoreDriver;
use super::world::{Driver, MakeDriver};

use Step::*;

fn store() -> Box<dyn Driver> {
    Box::new(StoreDriver::default())
}

fn legacy() -> Box<dyn Driver> {
    Box::new(LegacyDriver::default())
}

fn synced_profile() -> Vec<Step> {
    vec![
        Launch,
        TurnOn("/chain"),
        AddProfile("p1", "S1"),
        UserSets("p1", "pin:a", Some("A")),
        UserSets("p1", "pin:b", Some("B")),
        Cycle,
    ]
}

fn with(prelude: Vec<Step>, body: Vec<Step>) -> Vec<Step> {
    let mut steps = prelude;
    steps.push(CrashFromHere);
    steps.extend(body);
    steps
}

pub fn all() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "turning_sync_on_and_the_first_pins",
            finding: "turn on",
            steps: with(
                vec![Launch],
                vec![
                    TurnOn("/chain"),
                    AddProfile("p1", "S1"),
                    UserSets("p1", "pin:a", Some("A")),
                    Cycle,
                ],
            ),
        },
        Scenario {
            name: "steady_pin_edits",
            finding: "R1-2, R1-11",
            steps: with(
                synced_profile(),
                vec![
                    UserSets("p1", "pin:c", Some("C")),
                    Cycle,
                    UserSets("p1", "pin:a", None),
                    Cycle,
                ],
            ),
        },
        Scenario {
            name: "a_download_that_drops_and_adds_pins",
            finding: "R1-3, R1-7",
            steps: with(
                synced_profile(),
                vec![
                    OtherWrites("p:S1", "pin:a", None),
                    OtherWrites("p:S1", "pin:d", Some("D")),
                    Cycle,
                ],
            ),
        },
        Scenario {
            name: "a_download_then_quit",
            finding: "R1-9",
            steps: with(
                synced_profile(),
                vec![OtherWrites("p:S1", "pin:d", Some("D")), Cycle, Quit],
            ),
        },
        Scenario {
            name: "a_missing_profile_added_back",
            finding: "R1-1, R2-1, R3-2",
            steps: with(
                {
                    let mut steps = synced_profile();
                    steps.extend([Relaunch, SessionRestoredWithout("p1"), Relaunch]);
                    steps
                },
                vec![Readd("S1", "p1"), Cycle],
            ),
        },
        Scenario {
            name: "deleting_a_profile_here",
            finding: "R2-5, R1-8",
            steps: with(
                synced_profile(),
                vec![UserDeletesProfile("p1"), Cycle, Cycle],
            ),
        },
        Scenario {
            name: "joining_again_after_an_older_build_left_its_state",
            finding: "R3-3, R2-3",
            steps: with(
                {
                    let mut steps = synced_profile();
                    steps.extend([Compact, OlderBuildLeftItsState, Relaunch]);
                    steps
                },
                vec![Join("/chain"), AddProfile("p2", "S2"), Cycle],
            ),
        },
        Scenario {
            name: "entering_the_phrase_after_the_keychain_lost_the_key",
            finding: "locked rejoin",
            steps: with(
                {
                    let mut steps = synced_profile();
                    steps.extend([
                        OtherWrites("p:S1", "pin:d", Some("D")),
                        Cycle,
                        KeychainLosesItsKeys,
                        Relaunch,
                    ]);
                    steps
                },
                vec![
                    EnterPhrase("/chain"),
                    UserSets("p1", "pin:e", Some("E")),
                    Cycle,
                ],
            ),
        },
        Scenario {
            name: "stopping_from_the_engine",
            finding: "R2-4",
            steps: with(synced_profile(), vec![Stop(false)]),
        },
        Scenario {
            name: "stopping_and_deleting_the_data",
            finding: "R2-4",
            steps: with(synced_profile(), vec![Stop(true)]),
        },
        Scenario {
            name: "a_stop_racing_a_save",
            finding: "R3-4",
            steps: with(synced_profile(), vec![StopRacingSave(false)]),
        },
        Scenario {
            name: "stopping_at_a_cold_start",
            finding: "R3-5, R1-13",
            steps: with(
                {
                    let mut steps = synced_profile();
                    steps.push(Quit);
                    steps
                },
                vec![StopCold],
            ),
        },
        Scenario {
            name: "compaction_between_edits",
            finding: "R1-6",
            steps: with(
                synced_profile(),
                vec![
                    UserSets("p1", "pin:c", Some("C")),
                    Cycle,
                    Compact,
                    OtherWrites("p:S1", "pin:b", None),
                    Cycle,
                ],
            ),
        },
    ]
}

pub struct Tally {
    pub name: &'static str,
    pub finding: &'static str,
    pub crash: Outcome,
    pub fail: Outcome,
}

pub fn run_all(make: MakeDriver, store: bool, limit: Option<usize>) -> Vec<Tally> {
    all()
        .into_iter()
        .map(|scenario| Tally {
            name: scenario.name,
            finding: scenario.finding,
            crash: crash_everywhere(&scenario, make, store, limit),
            fail: fail_everywhere(&scenario, make, store),
        })
        .collect()
}

fn summary(label: &str, tallies: &[Tally], started: Instant) -> String {
    let mut out = format!("{label}: {:.1}s\n", started.elapsed().as_secs_f64());
    let (mut boundaries, mut runs) = (0, 0);
    for t in tallies {
        boundaries += t.crash.boundaries;
        runs += t.crash.runs + t.fail.runs;
        let mut broken: Vec<u8> = t
            .crash
            .invariants()
            .union(&t.fail.invariants())
            .copied()
            .collect();
        broken.sort();
        out += &format!(
            "  {:<52} {:<16} boundaries {:>3} relaunches {:>4} broken {:?} {}\n",
            t.name,
            t.finding,
            t.crash.boundaries,
            t.crash.runs + t.fail.runs,
            broken,
            t.crash
                .first()
                .or_else(|| t.fail.first())
                .unwrap_or_default()
        );
    }
    out += &format!("  total boundaries {boundaries}, relaunches {runs}\n");
    out
}

#[test]
fn the_store_keeps_every_invariant_at_every_crash_point_and_failed_write() {
    let started = Instant::now();
    let tallies = run_all(store, true, None);
    let report = summary("store", &tallies, started);
    eprintln!("{report}");
    let _ = std::fs::write(std::env::temp_dir().join("w81-store-harness.txt"), &report);
    for t in &tallies {
        assert!(
            t.crash.broken.is_empty() && t.fail.broken.is_empty(),
            "{}: {}",
            t.name,
            t.crash
                .first()
                .or_else(|| t.fail.first())
                .unwrap_or_default()
        );
    }
}

#[test]
fn todays_files_break_invariants_the_store_keeps() {
    let started = Instant::now();
    let tallies = run_all(legacy, false, None);
    let report = summary("legacy files.rs", &tallies, started);
    eprintln!("{report}");
    let _ = std::fs::write(std::env::temp_dir().join("w81-legacy-harness.txt"), &report);
    let broke = |name: &str| {
        tallies
            .iter()
            .find(|t| t.name == name)
            .map(|t| {
                t.crash
                    .invariants()
                    .union(&t.fail.invariants())
                    .copied()
                    .collect()
            })
            .unwrap_or_else(std::collections::BTreeSet::new)
    };
    for (open, invariant) in [
        ("a_missing_profile_added_back", 3),
        ("joining_again_after_an_older_build_left_its_state", 9),
        ("a_stop_racing_a_save", 6),
        ("stopping_at_a_cold_start", 6),
    ] {
        assert!(
            broke(open).contains(&invariant),
            "{open} should break invariant {invariant} against today's files.rs, broke {:?}",
            broke(open)
        );
    }
    assert!(
        !broke("stopping_from_the_engine").contains(&6),
        "only the racing stop comes back locked"
    );
}

fn store_marking_again() -> Box<dyn Driver> {
    let mut driver = StoreDriver::default();
    driver.marks_again_at_launch = true;
    Box::new(driver)
}

#[test]
fn posting_an_unacked_mark_again_at_launch_would_publish_deletions() {
    let scenario = all()
        .into_iter()
        .find(|s| s.name == "a_download_that_drops_and_adds_pins")
        .expect("scenario");
    let outcome = crash_everywhere(&scenario, store_marking_again, true, Some(1));
    assert!(
        !outcome.broken.is_empty(),
        "re-posting StoreMark at launch should let a lagging session look current"
    );
    assert!(
        crash_everywhere(&scenario, store, true, None)
            .broken
            .is_empty()
    );
}

fn store_migrating() -> Box<dyn Driver> {
    let mut driver = StoreDriver::default();
    driver.migrate_on_launch = true;
    Box::new(driver)
}

pub const LEGACY_SHAPES: &[&str] = &[
    "with-device",
    "main-deviceless",
    "main-deviceless-local",
    "foreign-deviceless",
    "rejoin-crash",
    "replace-part",
    "unmarked",
    "scope-gen-moved",
    "disabled",
];

#[test]
fn migrating_each_legacy_shape_keeps_the_safety_invariants_at_every_crash_point() {
    let started = Instant::now();
    let mut report = String::new();
    for shape in LEGACY_SHAPES {
        let scenario = Scenario {
            name: shape,
            finding: "migration",
            steps: vec![
                Legacy(shape),
                CrashFromHere,
                Launch,
                Cycle,
                UserSets("default", "pin:new", Some("N")),
                Cycle,
            ],
        };
        let crash = crash_everywhere_with(&scenario, store_migrating, true, None, false);
        report += &format!(
            "  {shape:<24} boundaries {:>3} relaunches {:>4} broken {:?} {}\n",
            crash.boundaries,
            crash.runs,
            crash.invariants(),
            crash.first().unwrap_or_default()
        );
        assert!(
            crash.broken.is_empty(),
            "{shape}: {}",
            crash.first().unwrap_or_default()
        );
    }
    eprintln!(
        "migration: {:.1}s\n{report}",
        started.elapsed().as_secs_f64()
    );
}
