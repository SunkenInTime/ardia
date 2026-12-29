use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use ui::plugins::inspector::{ProcessRow, Stream, TailLine};

use super::proc_stats::{self, CpuMeter};

pub const TAIL_LINES: usize = 40;
pub const TAIL_LINE_BYTES: usize = 512;
pub const MAX_TRACKED: usize = 64;

pub type Killer = Arc<dyn Fn() + Send + Sync>;

struct Tracked {
    pid: u32,
    argv: Vec<String>,
    tail: VecDeque<TailLine>,
    partial: [String; 2],
    kill: Killer,
}

#[derive(Default)]
pub struct ProcessLedger {
    live: Mutex<BTreeMap<u64, Tracked>>,
}

fn clip(text: &str) -> String {
    if text.len() <= TAIL_LINE_BYTES {
        return text.to_owned();
    }
    let mut end = TAIL_LINE_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

pub fn inert(text: &str) -> String {
    let spaced = text.replace('\t', " ");
    crate::control_doorbell::prompt_text(&spaced, spaced.len())
}

fn stream_of(name: &str) -> Stream {
    if name == "stderr" {
        Stream::Stderr
    } else {
        Stream::Stdout
    }
}

fn slot(stream: Stream) -> usize {
    match stream {
        Stream::Stdout => 0,
        Stream::Stderr => 1,
    }
}

impl Tracked {
    fn push(&mut self, stream: Stream, text: &str) {
        if self.tail.len() >= TAIL_LINES {
            self.tail.pop_front();
        }
        self.tail.push_back(TailLine {
            stream,
            text: clip(&inert(text)),
        });
    }

    fn take(&mut self, stream: Stream, data: &str) {
        let carried = std::mem::take(&mut self.partial[slot(stream)]);
        let joined = carried + data;
        let mut pieces = joined.split('\n').peekable();
        while let Some(piece) = pieces.next() {
            if pieces.peek().is_none() {
                self.partial[slot(stream)] = clip(piece);
            } else {
                self.push(stream, piece);
            }
        }
    }

    fn row(&self, id: u64) -> ProcessRow {
        let mut tail: Vec<TailLine> = self.tail.iter().cloned().collect();
        for stream in [Stream::Stdout, Stream::Stderr] {
            let partial = &self.partial[slot(stream)];
            if !partial.is_empty() {
                tail.push(TailLine {
                    stream,
                    text: inert(partial),
                });
            }
        }
        ProcessRow {
            id,
            pid: self.pid,
            argv: self.argv.iter().map(|arg| inert(arg)).collect(),
            cpu_percent: None,
            rss_bytes: None,
            tail,
        }
    }
}

impl ProcessLedger {
    pub fn started(&self, id: u64, pid: u32, argv: Vec<String>, kill: Killer) -> bool {
        let mut live = self.live.lock();
        if live.len() >= MAX_TRACKED && !live.contains_key(&id) {
            return false;
        }
        live.insert(
            id,
            Tracked {
                pid,
                argv,
                tail: VecDeque::new(),
                partial: [String::new(), String::new()],
                kill,
            },
        );
        true
    }

    pub fn output(&self, id: u64, stream: &str, data: &str) {
        if let Some(tracked) = self.live.lock().get_mut(&id) {
            tracked.take(stream_of(stream), data);
        }
    }

    pub fn ended(&self, id: u64) -> bool {
        self.live.lock().remove(&id).is_some()
    }

    pub fn kill(&self, id: u64) -> bool {
        let Some(kill) = self
            .live
            .lock()
            .get(&id)
            .map(|tracked| Arc::clone(&tracked.kill))
        else {
            return false;
        };
        kill();
        true
    }

    pub fn len(&self) -> usize {
        self.live.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.live.lock().is_empty()
    }

    pub fn rows(&self) -> Vec<ProcessRow> {
        self.live
            .lock()
            .iter()
            .map(|(id, tracked)| tracked.row(*id))
            .collect()
    }

    pub fn sampled_rows(&self, meter: &mut CpuMeter, now: Instant) -> Vec<ProcessRow> {
        let mut rows = self.rows();
        for row in &mut rows {
            if let Some(sample) = proc_stats::sample(row.pid) {
                row.rss_bytes = Some(sample.rss_bytes);
                row.cpu_percent = meter.percent(row.pid, sample, now);
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn quiet() -> Killer {
        Arc::new(|| {})
    }

    #[test]
    fn output_is_split_into_lines_per_stream_and_keeps_the_unfinished_line() {
        let ledger = ProcessLedger::default();
        assert!(ledger.started(1, 77, vec!["opencode".into(), "run".into()], quiet()));
        ledger.output(1, "stdout", "hel");
        ledger.output(1, "stderr", "oops\n");
        ledger.output(1, "stdout", "lo\r\nwor");
        let row = &ledger.rows()[0];
        assert_eq!(row.pid, 77);
        assert_eq!(row.argv, vec!["opencode", "run"]);
        let tail: Vec<(Stream, &str)> = row
            .tail
            .iter()
            .map(|line| (line.stream, line.text.as_str()))
            .collect();
        assert_eq!(
            tail,
            vec![
                (Stream::Stderr, "oops"),
                (Stream::Stdout, "hello"),
                (Stream::Stdout, "wor"),
            ]
        );
    }

    #[test]
    fn the_tail_keeps_only_the_newest_lines_and_clips_long_ones() {
        let ledger = ProcessLedger::default();
        ledger.started(1, 1, Vec::new(), quiet());
        for at in 0..(TAIL_LINES + 10) {
            ledger.output(1, "stdout", &format!("line {at}\n"));
        }
        ledger.output(
            1,
            "stdout",
            &format!("{}\n", "x".repeat(TAIL_LINE_BYTES * 2)),
        );
        let row = &ledger.rows()[0];
        assert_eq!(row.tail.len(), TAIL_LINES);
        assert_eq!(row.tail[0].text, "line 11");
        assert!(row.tail.last().unwrap().text.len() <= TAIL_LINE_BYTES + "…".len());
    }

    #[test]
    fn kill_runs_the_process_killer_and_ended_forgets_the_process() {
        let ledger = ProcessLedger::default();
        let killed = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&killed);
        ledger.started(
            9,
            123,
            vec!["sleep".into()],
            Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        );
        assert!(ledger.kill(9));
        assert_eq!(killed.load(Ordering::SeqCst), 1);
        assert!(!ledger.kill(10));
        assert!(ledger.ended(9));
        assert!(!ledger.kill(9));
        assert!(ledger.is_empty());
    }

    #[test]
    fn control_and_bidi_characters_never_reach_the_inspector() {
        let ledger = ProcessLedger::default();
        ledger.started(1, 1, vec!["run\u{202e}gpj.exe".into()], quiet());
        ledger.output(
            1,
            "stdout",
            "\u{1b}[31mred\u{7}\tdone\u{200f}\r\nhalf\u{2066}",
        );
        let row = &ledger.rows()[0];
        assert_eq!(row.argv, vec!["rungpj.exe"]);
        let tail: Vec<&str> = row.tail.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(tail, vec!["[31mred done", "half"]);
    }

    #[test]
    fn a_killer_that_reports_output_does_not_deadlock_the_ledger() {
        let ledger = Arc::new(ProcessLedger::default());
        let inner = Arc::downgrade(&ledger);
        ledger.started(
            4,
            1,
            Vec::new(),
            Arc::new(move || {
                if let Some(ledger) = inner.upgrade() {
                    ledger.output(4, "stderr", "killed\n");
                    ledger.ended(4);
                }
            }),
        );
        assert!(ledger.kill(4));
        assert!(ledger.is_empty());
    }

    #[test]
    fn the_ledger_tracks_a_bounded_number_of_processes() {
        let ledger = ProcessLedger::default();
        for id in 0..MAX_TRACKED as u64 {
            assert!(ledger.started(id, 1, Vec::new(), quiet()));
        }
        assert!(!ledger.started(MAX_TRACKED as u64, 1, Vec::new(), quiet()));
        assert_eq!(ledger.len(), MAX_TRACKED);
    }

    #[test]
    fn a_live_process_gets_rss_and_then_cpu_from_the_native_sampler() {
        let ledger = ProcessLedger::default();
        ledger.started(1, std::process::id(), vec!["ardia".into()], quiet());
        let mut meter = CpuMeter::default();
        let start = Instant::now();
        let first = ledger.sampled_rows(&mut meter, start);
        assert!(first[0].rss_bytes.is_some_and(|rss| rss > 0));
        assert_eq!(
            first[0].cpu_percent, None,
            "the first sample has no baseline"
        );
        let busy_until = Instant::now() + std::time::Duration::from_millis(20);
        let mut spin = 0u64;
        while Instant::now() < busy_until {
            spin = spin.wrapping_add(1);
        }
        assert!(spin > 0);
        let second = ledger.sampled_rows(&mut meter, Instant::now());
        assert!(second[0].cpu_percent.is_some_and(|cpu| cpu >= 0.0));
    }
}
