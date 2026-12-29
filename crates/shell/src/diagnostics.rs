use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;

pub const CONSOLE_LINES: usize = 200;
pub const CONSOLE_LINE_BYTES: usize = 2048;
pub const RENDER_VIEWS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConsoleLevel {
    Debug,
    Log,
    Warn,
    Error,
}

impl ConsoleLevel {
    pub fn parse(level: &str) -> ConsoleLevel {
        match level {
            "error" => ConsoleLevel::Error,
            "warn" => ConsoleLevel::Warn,
            "debug" => ConsoleLevel::Debug,
            _ => ConsoleLevel::Log,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ConsoleLevel::Debug => "debug",
            ConsoleLevel::Log => "log",
            ConsoleLevel::Warn => "warn",
            ConsoleLevel::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleLine {
    pub at_ms: u64,
    pub level: ConsoleLevel,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderTiming {
    pub renders: u64,
    pub last_ms: f64,
    pub average_ms: f64,
    pub peak_ms: f64,
}

impl RenderTiming {
    fn note(&mut self, took: Duration) {
        let ms = took.as_secs_f64() * 1000.0;
        self.renders = self.renders.saturating_add(1);
        self.last_ms = ms;
        self.peak_ms = self.peak_ms.max(ms);
        self.average_ms += (ms - self.average_ms) / self.renders as f64;
    }
}

#[derive(Default)]
pub struct Diagnostics {
    console: Mutex<VecDeque<ConsoleLine>>,
    dropped: Mutex<u64>,
    renders: Mutex<BTreeMap<String, RenderTiming>>,
}

fn clipped(message: &str) -> String {
    if message.len() <= CONSOLE_LINE_BYTES {
        return message.to_owned();
    }
    let mut end = CONSOLE_LINE_BYTES;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &message[..end])
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            since.as_millis().min(u128::from(u64::MAX)) as u64
        })
}

impl Diagnostics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn log(&self, level: ConsoleLevel, message: &str) {
        self.log_at(now_ms(), level, message);
    }

    pub fn log_at(&self, at_ms: u64, level: ConsoleLevel, message: &str) {
        let mut console = self.console.lock();
        if console.len() >= CONSOLE_LINES {
            console.pop_front();
            *self.dropped.lock() += 1;
        }
        console.push_back(ConsoleLine {
            at_ms,
            level,
            message: clipped(message),
        });
    }

    pub fn console(&self) -> Vec<ConsoleLine> {
        self.console.lock().iter().cloned().collect()
    }

    pub fn dropped_lines(&self) -> u64 {
        *self.dropped.lock()
    }

    pub fn record_render(&self, view: &str, took: Duration) {
        let mut renders = self.renders.lock();
        if !renders.contains_key(view) && renders.len() >= RENDER_VIEWS {
            return;
        }
        renders.entry(view.to_owned()).or_default().note(took);
    }

    pub fn renders(&self) -> Vec<(String, RenderTiming)> {
        self.renders
            .lock()
            .iter()
            .map(|(view, timing)| (view.clone(), *timing))
            .collect()
    }

    pub fn clear(&self) {
        self.console.lock().clear();
        *self.dropped.lock() = 0;
        self.renders.lock().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_keeps_the_newest_lines_and_counts_what_it_dropped() {
        let diagnostics = Diagnostics::new();
        for at in 0..(CONSOLE_LINES as u64 + 5) {
            diagnostics.log_at(at, ConsoleLevel::Log, &format!("line {at}"));
        }
        let lines = diagnostics.console();
        assert_eq!(lines.len(), CONSOLE_LINES);
        assert_eq!(lines[0].message, "line 5");
        assert_eq!(
            lines.last().map(|line| line.at_ms),
            Some(CONSOLE_LINES as u64 + 4)
        );
        assert_eq!(diagnostics.dropped_lines(), 5);
        diagnostics.clear();
        assert!(diagnostics.console().is_empty());
        assert_eq!(diagnostics.dropped_lines(), 0);
    }

    #[test]
    fn long_lines_are_clipped_on_a_character_boundary() {
        let diagnostics = Diagnostics::new();
        let long = "é".repeat(CONSOLE_LINE_BYTES);
        diagnostics.log(ConsoleLevel::Warn, &long);
        let line = &diagnostics.console()[0];
        assert_eq!(line.level, ConsoleLevel::Warn);
        assert!(line.message.len() <= CONSOLE_LINE_BYTES + "…".len());
        assert!(line.message.ends_with('…'));
    }

    #[test]
    fn levels_parse_from_the_console_shim_names() {
        assert_eq!(ConsoleLevel::parse("error"), ConsoleLevel::Error);
        assert_eq!(ConsoleLevel::parse("warn"), ConsoleLevel::Warn);
        assert_eq!(ConsoleLevel::parse("debug"), ConsoleLevel::Debug);
        assert_eq!(ConsoleLevel::parse("info"), ConsoleLevel::Log);
        assert_eq!(ConsoleLevel::Log.as_str(), "log");
    }

    #[test]
    fn render_timing_tracks_last_average_and_peak_per_view() {
        let diagnostics = Diagnostics::new();
        diagnostics.record_render("src/panel.tsx", Duration::from_micros(2_000));
        diagnostics.record_render("src/panel.tsx", Duration::from_micros(6_000));
        diagnostics.record_render("src/panel.tsx", Duration::from_micros(1_000));
        diagnostics.record_render("src/footer.tsx", Duration::from_micros(500));
        let renders = diagnostics.renders();
        let (_, panel) = renders
            .iter()
            .find(|(view, _)| view == "src/panel.tsx")
            .expect("the panel was timed");
        assert_eq!(panel.renders, 3);
        assert!((panel.last_ms - 1.0).abs() < 1e-9);
        assert!((panel.peak_ms - 6.0).abs() < 1e-9);
        assert!((panel.average_ms - 3.0).abs() < 1e-9);
        assert_eq!(renders.len(), 2);
    }

    #[test]
    fn render_timing_stops_adding_views_at_its_cap() {
        let diagnostics = Diagnostics::new();
        for view in 0..(RENDER_VIEWS + 3) {
            diagnostics.record_render(&format!("v{view}"), Duration::from_millis(1));
        }
        assert_eq!(diagnostics.renders().len(), RENDER_VIEWS);
        diagnostics.record_render("v0", Duration::from_millis(3));
        let renders = diagnostics.renders();
        let (_, first) = renders.iter().find(|(view, _)| view == "v0").unwrap();
        assert_eq!(first.renders, 2);
    }
}
