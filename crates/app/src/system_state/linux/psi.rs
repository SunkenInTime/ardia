use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

use super::read_at_start;
use crate::system_state::MemoryPressure;

const OWN_CGROUP: &str = "/proc/self/cgroup";
const CGROUP_MOUNT: &str = "/sys/fs/cgroup";
const SYSTEM_MEMORY_PRESSURE: &str = "/proc/pressure/memory";
const PROC_MAGIC: i64 = 0x9fa0;
const CGROUP2_MAGIC: i64 = 0x6367_7270;
const PSI_TRIGGER: &[u8] = b"some 150000 2000000\0";
const TRIGGER_STALL_US: u64 = 150_000;
const TRIGGER_WINDOW_US: u64 = 2_000_000;
const SHORTEST_WINDOW_US: u64 = 500_000;
const MEASURE_WAIT_MS: i32 = 1_000;
const ELEVATED_WAIT_MS: i32 = 30_000;
pub(super) const POLLED_WAIT_MS: i32 = 30_000;
const ARMED_WAIT_MS: i32 = 60_000;
pub(super) const NO_PSI: u8 = u8::MAX;

static PSI_LEVEL: AtomicU8 = AtomicU8::new(NO_PSI);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PsiTotals {
    some: u64,
    some_avg10: f64,
    full: Option<u64>,
    full_avg10: Option<f64>,
}

pub(super) fn parse_psi(text: &str) -> Option<PsiTotals> {
    let mut totals: Option<PsiTotals> = None;
    for line in text.lines() {
        let (some, rest) = match line.split_once(' ') {
            Some(("some", rest)) => (true, rest),
            Some(("full", rest)) => (false, rest),
            _ => continue,
        };
        let field = |name: &str| {
            rest.split(' ')
                .find_map(|token| token.strip_prefix(name)?.strip_prefix('='))
        };
        let average = field("avg10")?
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite() && (0.0..=100.0).contains(value))?;
        let total: u64 = field("total")?.parse().ok()?;
        if some {
            let entry = totals.get_or_insert(PsiTotals {
                some: total,
                some_avg10: average,
                full: None,
                full_avg10: None,
            });
            entry.some = total;
            entry.some_avg10 = average;
        } else {
            let entry = totals.as_mut()?;
            entry.full = Some(total);
            entry.full_avg10 = Some(average);
        }
    }
    totals
}

fn classify(some: f64, full: f64, current: MemoryPressure) -> MemoryPressure {
    let holds_critical = current == MemoryPressure::Critical && (full >= 0.05 || some >= 0.20);
    if full >= 0.10 || some >= 0.40 || holds_critical {
        MemoryPressure::Critical
    } else if some >= 0.10 || (current != MemoryPressure::Normal && some >= 0.05) {
        MemoryPressure::Warning
    } else {
        MemoryPressure::Normal
    }
}

pub(super) fn worse(left: MemoryPressure, right: MemoryPressure) -> MemoryPressure {
    if right.severity() > left.severity() {
        right
    } else {
        left
    }
}

fn from_severity(severity: u8) -> MemoryPressure {
    match severity {
        0 => MemoryPressure::Normal,
        1 => MemoryPressure::Warning,
        _ => MemoryPressure::Critical,
    }
}

fn classify_averages(totals: PsiTotals, current: MemoryPressure) -> MemoryPressure {
    classify(
        totals.some_avg10 / 100.0,
        totals.full_avg10.unwrap_or(0.0) / 100.0,
        current,
    )
}

#[derive(Debug, Default)]
pub(super) struct PsiTracker {
    level: MemoryPressure,
    measured: Option<(PsiTotals, u64)>,
    samples: Vec<(PsiTotals, u64)>,
    measuring: Option<(PsiTotals, u64)>,
}

impl PsiTracker {
    pub(super) fn observe(
        &mut self,
        totals: PsiTotals,
        now_us: u64,
        triggered: bool,
    ) -> MemoryPressure {
        let went_back = self
            .measured
            .iter()
            .chain(&self.measuring)
            .chain(self.samples.last())
            .any(|(last, last_us)| {
                totals.some < last.some
                    || matches!((totals.full, last.full), (Some(now), Some(then)) if now < then)
                    || now_us < *last_us
            });
        let now = (totals, now_us);
        let Some(base) = self.measured.filter(|_| !went_back) else {
            if self.samples.is_empty() {
                self.level = classify_averages(totals, self.level);
            }
            self.samples.clear();
            self.samples.push(now);
            self.measured = Some(now);
            self.measuring = triggered.then_some(now);
            return self.level;
        };
        let current = self.level;
        let level_since = |(then, then_us): (PsiTotals, u64)| {
            let window = now_us - then_us;
            if window < SHORTEST_WINDOW_US {
                return None;
            }
            let stall = |now: u64, then: u64| (now - then) as f64 / window as f64;
            let full = match (totals.full, then.full) {
                (Some(now), Some(then)) => stall(now, then),
                _ => 0.0,
            };
            Some(classify(stall(totals.some, then.some), full, current))
        };
        let since_base = level_since(base);
        let since_trigger = self.measuring.and_then(level_since);
        if let Some(level) = since_base.into_iter().chain(since_trigger).reduce(worse) {
            let still_measuring = self.measuring.is_some() && since_trigger.is_none();
            self.level = if still_measuring {
                worse(self.level, level)
            } else {
                level
            };
        }
        let horizon = now_us.saturating_sub(TRIGGER_WINDOW_US);
        let expired = self.samples[1..].partition_point(|&(_, at)| at <= horizon);
        self.samples.drain(..expired);
        if triggered && totals.some - self.samples[0].0.some >= TRIGGER_STALL_US {
            self.level = worse(self.level, MemoryPressure::Warning);
        }
        self.samples.push(now);
        if since_base.is_some() {
            self.measured = Some(now);
        }
        if triggered || since_trigger.is_some() {
            self.measuring = triggered.then_some(now);
        }
        self.level
    }

    pub(super) fn wait_ms(&self, armed: bool) -> i32 {
        if self.measuring.is_some() {
            MEASURE_WAIT_MS
        } else if self.level != MemoryPressure::Normal {
            ELEVATED_WAIT_MS
        } else if armed {
            ARMED_WAIT_MS
        } else {
            POLLED_WAIT_MS
        }
    }
}

pub(super) fn own_cgroup(proc_self_cgroup: &str) -> Option<&str> {
    let path = proc_self_cgroup
        .lines()
        .find_map(|line| line.strip_prefix("0::"))?;
    (path.starts_with('/') && !path.split('/').any(|part| part == "." || part == ".."))
        .then_some(path)
}

pub(super) fn pressure_files(proc_self_cgroup: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Some(cgroup) = own_cgroup(proc_self_cgroup) {
        let local = if cgroup == "/" {
            format!("{CGROUP_MOUNT}/memory.pressure")
        } else {
            format!("{CGROUP_MOUNT}{cgroup}/memory.pressure")
        };
        files.push(PathBuf::from(local));
    }
    files.push(PathBuf::from(SYSTEM_MEMORY_PRESSURE));
    files
}

pub(super) fn own_pressure_files() -> Vec<PathBuf> {
    pressure_files(&crate::posix::read_lossy(OWN_CGROUP).unwrap_or_default())
}

pub(super) fn read_psi(file: &File) -> Option<PsiTotals> {
    let mut buffer = [0u8; 512];
    let length = read_at_start(file, &mut buffer)?;
    parse_psi(&String::from_utf8_lossy(&buffer[..length]))
}

fn pressure_filesystem(file: &File) -> bool {
    let mut info: libc::statfs = unsafe { std::mem::zeroed() };
    let read = unsafe { libc::fstatfs(file.as_raw_fd(), &raw mut info) } == 0;
    read && matches!(info.f_type as i64, PROC_MAGIC | CGROUP2_MAGIC)
}

fn arm(mut file: &File) -> bool {
    loop {
        match file.write(PSI_TRIGGER) {
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            result => return result.is_ok_and(|written| written == PSI_TRIGGER.len()),
        }
    }
}

pub(super) struct PsiSource {
    pub(super) path: PathBuf,
    pub(super) file: File,
    pub(super) armed: bool,
    pub(super) triggered: bool,
    pub(super) tracker: PsiTracker,
}

pub(super) fn open_psi(path: &Path) -> Option<PsiSource> {
    let source = |file, armed| PsiSource {
        path: path.to_path_buf(),
        file,
        armed,
        triggered: false,
        tracker: PsiTracker::default(),
    };
    if let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
        && pressure_filesystem(&file)
        && read_psi(&file).is_some()
        && arm(&file)
    {
        return Some(source(file, true));
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .ok()?;
    read_psi(&file)?;
    Some(source(file, false))
}

fn sampled_psi_pressure() -> Option<MemoryPressure> {
    own_pressure_files()
        .iter()
        .filter_map(|path| parse_psi(&crate::posix::read_lossy(path)?))
        .map(|totals| classify_averages(totals, MemoryPressure::Normal))
        .reduce(worse)
}

pub(super) fn psi_pressure() -> Option<MemoryPressure> {
    match PSI_LEVEL.load(Ordering::Acquire) {
        NO_PSI => sampled_psi_pressure(),
        severity => Some(from_severity(severity)),
    }
}

pub(super) fn sync_sources(
    sources: &mut Vec<PsiSource>,
    wanted: &[PathBuf],
    mut open: impl FnMut(&Path) -> Option<PsiSource>,
) {
    sources.retain(|source| wanted.contains(&source.path));
    for path in wanted {
        if !sources.iter().any(|source| source.path == *path)
            && let Some(source) = open(path)
        {
            sources.push(source);
        }
    }
}

pub(super) fn store_level(severity: u8) {
    PSI_LEVEL.store(severity, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn totals(some: u64, some_avg10: f64, full: u64) -> PsiTotals {
        PsiTotals {
            some,
            some_avg10,
            full: Some(full),
            full_avg10: Some(0.0),
        }
    }

    #[test]
    fn psi_parses_some_and_full_and_rejects_garbage() {
        let text = concat!(
            "some avg10=12.50 avg60=1.00 avg300=0.00 total=900\n",
            "full avg10=0.00 avg60=0.00 avg300=0.00 total=40\n"
        );
        assert_eq!(parse_psi(text), Some(totals(900, 12.5, 40)));
        assert_eq!(
            parse_psi("some avg10=0.00 avg60=0.00 avg300=0.00 total=7\n").map(|psi| psi.full),
            Some(None)
        );
        assert_eq!(
            parse_psi("full avg10=0.00 avg60=0.00 avg300=0.00 total=7\n"),
            None
        );
        assert_eq!(
            parse_psi("some avg10=NaN avg60=0.00 avg300=0.00 total=7\n"),
            None
        );
        assert_eq!(parse_psi("some avg10=1.00 total=-1\n"), None);
        assert_eq!(parse_psi(""), None);
    }

    #[test]
    fn psi_tracker_classifies_stall_with_hysteresis() {
        let mut tracker = PsiTracker::default();
        assert_eq!(
            tracker.observe(totals(0, 45.0, 0), 0, false),
            MemoryPressure::Critical
        );
        tracker = PsiTracker::default();
        assert_eq!(
            tracker.observe(totals(0, 0.0, 0), 0, false),
            MemoryPressure::Normal
        );
        assert_eq!(tracker.wait_ms(true), ARMED_WAIT_MS);
        assert_eq!(tracker.wait_ms(false), POLLED_WAIT_MS);
        assert_eq!(
            tracker.observe(totals(150_000, 0.0, 0), 2_000_000, true),
            MemoryPressure::Warning
        );
        assert_eq!(tracker.wait_ms(true), MEASURE_WAIT_MS);
        assert_eq!(
            tracker.observe(totals(150_010, 0.0, 0), 2_100_000, false),
            MemoryPressure::Warning
        );
        let steps = [
            (600_000, 0, MemoryPressure::Critical),
            (850_000, 0, MemoryPressure::Critical),
            (1_000_000, 0, MemoryPressure::Warning),
            (1_060_000, 0, MemoryPressure::Warning),
            (1_100_000, 0, MemoryPressure::Normal),
            (1_200_000, 100_000, MemoryPressure::Critical),
        ];
        for (second, (some, full, expected)) in (3u64..).zip(steps) {
            let now_us = second * 1_000_000;
            assert_eq!(
                tracker.observe(totals(some, 0.0, full), now_us, false),
                expected,
                "{second}"
            );
        }
        assert_eq!(tracker.wait_ms(true), ELEVATED_WAIT_MS);
        assert_eq!(
            tracker.observe(totals(5, 0.0, 0), 9_000_000, false),
            MemoryPressure::Critical
        );
    }

    #[test]
    fn psi_trigger_warns_only_on_recent_stall() {
        assert_eq!(
            PSI_TRIGGER,
            format!("some {TRIGGER_STALL_US} {TRIGGER_WINDOW_US}\0").as_bytes()
        );
        let (normal, warning) = (MemoryPressure::Normal, MemoryPressure::Warning);
        let steps = [
            (1_000_000, 0, false, normal, ARMED_WAIT_MS),
            (1_000_034, 711_000, true, normal, MEASURE_WAIT_MS),
            (1_000_034, 1_477_000, true, normal, MEASURE_WAIT_MS),
            (1_000_130, 2_477_000, false, normal, ARMED_WAIT_MS),
            (1_200_130, 32_477_000, false, normal, ARMED_WAIT_MS),
            (1_200_164, 35_477_000, true, normal, MEASURE_WAIT_MS),
            (1_200_164, 40_000_000, true, normal, MEASURE_WAIT_MS),
            (1_200_164, 41_000_000, false, normal, ARMED_WAIT_MS),
            (1_290_164, 42_000_000, false, normal, ARMED_WAIT_MS),
            (1_350_164, 42_300_000, true, warning, MEASURE_WAIT_MS),
            (1_425_164, 43_300_000, false, warning, ELEVATED_WAIT_MS),
            (1_500_164, 44_300_000, true, warning, MEASURE_WAIT_MS),
            (1_500_164, 45_300_000, false, normal, ARMED_WAIT_MS),
            (7, 46_000_000, true, normal, MEASURE_WAIT_MS),
            (7, 47_000_000, false, normal, ARMED_WAIT_MS),
            (7, 50_000_000, false, normal, ARMED_WAIT_MS),
            (120_007, 50_400_000, false, normal, ARMED_WAIT_MS),
            (120_007, 51_400_000, false, normal, ARMED_WAIT_MS),
            (150_007, 52_401_000, true, normal, MEASURE_WAIT_MS),
            (210_007, 52_801_000, true, normal, MEASURE_WAIT_MS),
            (295_007, 53_801_000, false, warning, ELEVATED_WAIT_MS),
        ];
        let mut tracker = PsiTracker::default();
        for (step, (some, now_us, triggered, level, wait)) in steps.into_iter().enumerate() {
            assert_eq!(
                tracker.observe(totals(some, 0.0, 0), now_us, triggered),
                level,
                "{step}"
            );
            assert_eq!(tracker.wait_ms(true), wait, "{step}");
        }
    }

    #[test]
    fn the_second_after_a_trigger_is_rated_without_the_quiet_time_before_it() {
        let (normal, warning) = (MemoryPressure::Normal, MemoryPressure::Warning);
        let quiet = (0, 0, 0, false, normal, ARMED_WAIT_MS);
        let trigger = (150_000, 0, 400_000, true, warning, MEASURE_WAIT_MS);
        let other_source_woke = (150_000, 0, 550_000, false, warning, MEASURE_WAIT_MS);
        let follow_up = (
            270_000,
            120_000,
            1_400_000,
            false,
            MemoryPressure::Critical,
            ELEVATED_WAIT_MS,
        );
        for steps in [
            vec![quiet, trigger, follow_up],
            vec![quiet, trigger, other_source_woke, follow_up],
        ] {
            let mut tracker = PsiTracker::default();
            for (step, (some, full, now_us, triggered, level, wait)) in
                steps.into_iter().enumerate()
            {
                assert_eq!(
                    tracker.observe(totals(some, 0.0, full), now_us, triggered),
                    level,
                    "{step}"
                );
                assert_eq!(tracker.wait_ms(true), wait, "{step}");
            }
        }
    }

    #[test]
    fn an_early_wake_never_ends_a_warning_that_is_still_being_measured() {
        let (normal, warning) = (MemoryPressure::Normal, MemoryPressure::Warning);
        let steps = [
            (0, 0, false, normal, ARMED_WAIT_MS),
            (130_000, 60_000_000, false, normal, ARMED_WAIT_MS),
            (150_000, 60_300_000, true, warning, MEASURE_WAIT_MS),
            (150_000, 60_500_000, false, warning, MEASURE_WAIT_MS),
            (208_300, 61_300_000, false, warning, ELEVATED_WAIT_MS),
            (208_300, 91_300_000, false, normal, ARMED_WAIT_MS),
        ];
        let mut tracker = PsiTracker::default();
        for (step, (some, now_us, triggered, level, wait)) in steps.into_iter().enumerate() {
            assert_eq!(
                tracker.observe(totals(some, 0.0, 0), now_us, triggered),
                level,
                "{step}"
            );
            assert_eq!(tracker.wait_ms(true), wait, "{step}");
        }
    }

    #[test]
    fn a_counter_that_drops_behind_a_partial_reading_restarts_the_count() {
        let reading = |full| PsiTotals {
            full,
            ..totals(0, 0.0, 0)
        };
        let mut tracker = PsiTracker::default();
        for (step, full) in [Some(900), None, Some(5)].into_iter().enumerate() {
            assert_eq!(
                tracker.observe(reading(full), step as u64 * 400_000, false),
                MemoryPressure::Normal,
                "{step}"
            );
        }
        tracker = PsiTracker::default();
        for (step, full) in [None, Some(900), None, Some(5)].into_iter().enumerate() {
            assert_eq!(
                tracker.observe(reading(full), step as u64 * 300_000, step == 1),
                MemoryPressure::Normal,
                "{step}"
            );
        }
    }

    #[test]
    fn pressure_files_watch_the_own_cgroup_first() {
        assert_eq!(
            pressure_files("0::/user.slice/app.scope\n"),
            vec![
                PathBuf::from("/sys/fs/cgroup/user.slice/app.scope/memory.pressure"),
                PathBuf::from(SYSTEM_MEMORY_PRESSURE)
            ]
        );
        assert_eq!(
            pressure_files("0::/\n"),
            vec![
                PathBuf::from("/sys/fs/cgroup/memory.pressure"),
                PathBuf::from(SYSTEM_MEMORY_PRESSURE)
            ]
        );
        for hostile in ["0::/a/../b\n", "0::relative\n", "1:name=systemd:/x\n", ""] {
            assert_eq!(
                pressure_files(hostile),
                vec![PathBuf::from(SYSTEM_MEMORY_PRESSURE)]
            );
        }
    }

    #[test]
    fn sync_sources_reopens_moved_cgroup_while_preserving_system_tracker() {
        let dir = tempfile::tempdir().expect("tempdir");
        let make = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, "some avg10=0.00 avg60=0.00 avg300=0.00 total=0\n")
                .expect("psi file");
            path
        };
        let cgroup_a = make("cgroup_a");
        let cgroup_b = make("cgroup_b");
        let system = make("system");
        let mut sources = vec![
            open_psi(&cgroup_a).expect("a"),
            open_psi(&system).expect("sys"),
        ];
        sources[1].tracker.observe(totals(0, 45.0, 0), 0, false);
        assert_eq!(sources[1].tracker.level, MemoryPressure::Critical);
        let wanted = vec![cgroup_b.clone(), system.clone()];
        sync_sources(&mut sources, &wanted, open_psi);
        assert_eq!(sources.len(), 2);
        assert!(sources.iter().all(|source| source.path != cgroup_a));
        let sys_source = sources
            .iter()
            .find(|source| source.path == system)
            .expect("system retained");
        assert_eq!(sys_source.tracker.level, MemoryPressure::Critical);
        let b_source = sources
            .iter()
            .find(|source| source.path == cgroup_b)
            .expect("cgroup b opened");
        assert_eq!(b_source.tracker.level, MemoryPressure::Normal);
    }
}
