use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

const WORKER_COUNT: usize = 4;

struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn case_weight(name: &str) -> usize {
    match name {
        "late-answer" => 6,
        "minimised" => 3,
        "behind-other-sheets"
        | "private-last-window"
        | "private-alone-ends"
        | "normal-not-on-private"
        | "unknown-session"
        | "quitting" => 2,
        _ => 1,
    }
}

fn partition_cases(cases: &[String], workers: usize) -> Vec<Vec<String>> {
    let count = workers.clamp(1, cases.len().max(1));
    let mut indexed: Vec<(usize, usize, &str)> = cases
        .iter()
        .enumerate()
        .map(|(index, name)| (case_weight(name), index, name.as_str()))
        .collect();
    indexed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut loads = vec![0usize; count];
    let mut groups = vec![Vec::new(); count];
    for (weight, _, name) in indexed {
        let target = loads
            .iter()
            .enumerate()
            .min_by_key(|&(_, load)| *load)
            .map(|(index, _)| index)
            .unwrap_or(0);
        loads[target] += weight;
        groups[target].push(name.to_owned());
    }
    groups.retain(|group| !group.is_empty());
    groups
}

#[test]
fn partition_cases_covers_every_case_once_and_balances_heavy_cases() {
    let names: Vec<String> = [
        "answered-once",
        "window-closes",
        "window-ordered-out",
        "late-answer",
        "behind-other-sheets",
        "minimised",
        "alone",
        "other-space",
        "private-same-session",
        "private-last-window",
        "private-alone",
        "private-alone-ends",
        "normal-not-on-private",
        "unknown-session",
        "open-panel",
        "format-menu",
        "quitting",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let groups = partition_cases(&names, WORKER_COUNT);
    assert_eq!(groups.len(), WORKER_COUNT);
    let flattened: BTreeSet<String> = groups.iter().flatten().cloned().collect();
    let expected: BTreeSet<String> = names.iter().cloned().collect();
    assert_eq!(flattened, expected);
    assert_eq!(groups.iter().map(Vec::len).sum::<usize>(), names.len());
    let late_bucket = groups
        .iter()
        .position(|group| group.iter().any(|name| name == "late-answer"))
        .expect("late-answer bucket");
    let minimised_bucket = groups
        .iter()
        .position(|group| group.iter().any(|name| name == "minimised"))
        .expect("minimised bucket");
    assert_ne!(late_bucket, minimised_bucket);
    let loads: Vec<usize> = groups
        .iter()
        .map(|group| group.iter().map(|name| case_weight(name)).sum())
        .collect();
    assert!(
        loads.iter().max().unwrap() - loads.iter().min().unwrap() <= 1,
        "unbalanced loads: {loads:?}"
    );
}

#[test]
fn a_save_panel_still_answers_when_its_window_closes() {
    if std::env::var_os("CI").is_none() && std::env::var_os("ARDIA_TEST_DESKTOP").is_none() {
        eprintln!(
            "skipped: opens real windows and file panels; set ARDIA_TEST_DESKTOP=1 on a Mac nobody is using"
        );
        return;
    }
    let out = std::env::temp_dir().join(format!("ardia-kept-panels-{}", std::process::id()));
    let _cleanup = RemoveOnDrop(out.clone());
    let built = Command::new("c++")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args([
            "-std=c++20",
            "-fobjc-arc",
            "-Wall",
            "-Werror",
            "-Isrc/macos",
            "tests/kept_panels.mm",
            "-framework",
            "AppKit",
            "-framework",
            "UniformTypeIdentifiers",
            "-o",
        ])
        .arg(&out)
        .output()
        .expect("compile the save panel test");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let listed = Command::new(&out)
        .arg("--list")
        .output()
        .expect("list the save panel cases");
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let cases: Vec<String> = String::from_utf8(listed.stdout)
        .expect("save panel case names must be utf-8")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    assert!(!cases.is_empty(), "expected at least one save panel case");
    let groups = partition_cases(&cases, WORKER_COUNT);
    let (tx, rx) = std::sync::mpsc::channel();
    let mut completed = BTreeSet::new();
    let mut failure = None;
    std::thread::scope(|scope| {
        for group in groups {
            let binary = &out;
            let tx = tx.clone();
            scope.spawn(move || {
                let output = Command::new(binary)
                    .args(&group)
                    .output()
                    .expect("run the save panel worker");
                let _ = tx.send((group, output));
            });
        }
        drop(tx);
        for (group, output) in rx {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !output.status.success() {
                eprintln!("save panel worker failed for {group:?}:\n{stderr}");
                failure.get_or_insert_with(|| {
                    format!("save panel worker failed for {group:?}:\n{stderr}")
                });
                continue;
            }
            for line in stderr.lines() {
                if let Some(name) = line.strip_prefix("ok ") {
                    assert!(
                        completed.insert(name.to_owned()),
                        "duplicate save panel case {name}"
                    );
                }
            }
        }
    });
    if let Some(message) = failure {
        panic!("{message}");
    }
    let expected: BTreeSet<String> = cases.into_iter().collect();
    assert_eq!(completed, expected);
}
