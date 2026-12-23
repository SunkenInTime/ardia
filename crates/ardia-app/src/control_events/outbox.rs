use std::collections::VecDeque;

use parking_lot::{Condvar, Mutex};

use super::LINE_BYTE_LIMIT;
use crate::counted::Counted;

const DECIDE: &str = "{\"decide\":";

#[derive(Clone, Copy)]
pub struct Limits {
    pub events: usize,
    pub bytes: usize,
}

pub const CLIENT: Limits = Limits {
    events: 4096,
    bytes: 32 * 1024 * 1024,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Queued,
    Refused,
    Closed,
}

struct Waiting {
    line: Counted<String>,
    event: bool,
}

impl Waiting {
    fn bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.line.get().len()
    }
}

#[derive(Default)]
struct Held {
    lines: VecDeque<Waiting>,
    events: usize,
    bytes: usize,
    dropped: u64,
    closed: bool,
}

impl Held {
    fn remove(&mut self, at: usize) -> Option<Waiting> {
        let waiting = self.lines.remove(at)?;
        self.bytes -= waiting.bytes();
        self.events -= usize::from(waiting.event);
        Some(waiting)
    }

    fn drop_oldest_event(&mut self) -> bool {
        let oldest = self.lines.iter().position(|waiting| waiting.event);
        let waiting = oldest.and_then(|at| self.remove(at));
        waiting.map(|waiting| self.miss(waiting)).is_some()
    }

    fn miss(&mut self, waiting: Waiting) {
        self.dropped += 1;
        let _counting = waiting.line.enter();
        ardia_telemetry::counts::count("cli_events_dropped");
    }

    fn mark(&mut self, line: &mut String) {
        if self.dropped == 0 {
            return;
        }
        let marker = format!("{{\"dropped\":{},", self.dropped);
        if line.starts_with('{') && line.len() + marker.len() <= LINE_BYTE_LIMIT {
            line.replace_range(..1, &marker);
            self.dropped = 0;
        }
    }
}

pub struct Outbox {
    limits: Limits,
    held: Mutex<Held>,
    ready: Condvar,
}

impl Outbox {
    pub fn within(limits: Limits) -> Self {
        Self {
            limits,
            held: Mutex::default(),
            ready: Condvar::new(),
        }
    }

    pub fn send(&self, line: Counted<String>) -> Sent {
        let event = !line.get().starts_with(DECIDE);
        let waiting = Waiting { line, event };
        let bytes = waiting.bytes();
        let mut held = self.held.lock();
        if held.closed {
            return Sent::Closed;
        }
        while held.bytes + bytes > self.limits.bytes || (event && held.events >= self.limits.events)
        {
            if held.drop_oldest_event() {
                continue;
            }
            if event {
                held.miss(waiting);
            }
            return Sent::Refused;
        }
        held.bytes += bytes;
        held.events += usize::from(event);
        held.lines.push_back(waiting);
        self.ready.notify_one();
        Sent::Queued
    }

    pub fn next(&self) -> Option<Counted<String>> {
        let mut held = self.held.lock();
        loop {
            if held.closed {
                return None;
            }
            if let Some(mut waiting) = held.remove(0) {
                if waiting.event {
                    held.mark(waiting.line.get_mut());
                }
                return Some(waiting.line);
            }
            self.ready.wait(&mut held);
        }
    }

    pub fn close(&self) {
        *self.held.lock() = Held {
            closed: true,
            ..Held::default()
        };
        self.ready.notify_all();
    }
}

#[cfg(test)]
mod tests;
