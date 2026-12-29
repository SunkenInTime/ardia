use serde_json::{Map, Value};

use super::{ATTRIBUTABLE, MAX_TRACE_EVENTS, TASKS, THREAD_NAME, field, num, text};

const DETAILED: [&str; 12] = [
    "EventTiming",
    "FrameCommittedInBrowser",
    "LargestImagePaint::Candidate",
    "LayoutShift",
    "ResourceFinish",
    "ResourceReceiveResponse",
    "ResourceSendRequest",
    "TracingStartedInBrowser",
    "firstContentfulPaint",
    "largestContentfulPaint::Candidate",
    "largestContentfulPaint::Invalidate",
    "navigationStart",
];

pub(super) struct Ev {
    pub(super) name: &'static str,
    pub(super) ph: char,
    pub(super) ts: f64,
    pub(super) dur: f64,
    pub(super) pid: f64,
    pub(super) tid: f64,
    pub(super) args: Option<Box<Value>>,
}

impl Ev {
    pub(super) fn arg(&self, key: &str) -> Option<&Value> {
        field(self.args.as_deref(), key)
    }

    pub(super) fn data(&self) -> Option<&Value> {
        self.arg("data")
    }

    pub(super) fn frame(&self) -> Option<String> {
        text(self.arg("frame"), 256).or_else(|| text(field(self.data(), "frame"), 256))
    }

    pub(super) fn bytes(&self) -> usize {
        size_of::<Self>()
            + self
                .args
                .as_ref()
                .map_or(0, |args| size_of::<Value>() + heap_bytes(args))
    }
}

fn heap_bytes(value: &Value) -> usize {
    match value {
        Value::String(text) => text.capacity(),
        Value::Array(items) => {
            items.capacity() * size_of::<Value>() + items.iter().map(heap_bytes).sum::<usize>()
        }
        Value::Object(fields) if !fields.is_empty() => {
            let slots = (fields.len() * 8 / 7 + 1).next_power_of_two().max(4);
            slots * (size_of::<(String, Value)>() + 2 * size_of::<usize>())
                + fields
                    .iter()
                    .map(|(key, value)| key.capacity() + heap_bytes(value))
                    .sum::<usize>()
        }
        _ => 0,
    }
}

fn with_only(fields: Map<String, Value>, keep: impl Fn(&str) -> bool) -> Map<String, Value> {
    fields.into_iter().filter(|(key, _)| keep(key)).collect()
}

fn normalized(raw: Value) -> Option<Ev> {
    let Value::Object(mut fields) = raw else {
        return None;
    };
    let given = fields.get("name")?.as_str().filter(|s| !s.is_empty())?;
    let ts = num(fields.get("ts"))?;
    let name = [THREAD_NAME]
        .iter()
        .chain(&TASKS)
        .chain(&DETAILED)
        .chain(ATTRIBUTABLE)
        .find(|known| **known == given)
        .copied()
        .unwrap_or_default();
    let mut phase = fields
        .get("ph")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .chars();
    let ph = phase.next().filter(|_| phase.next().is_none());
    let args = match fields.remove("args") {
        Some(Value::Object(args)) if !name.is_empty() => {
            let mut args = with_only(args, |key| matches!(key, "data" | "frame" | "name"));
            if let Some(Value::Object(data)) = args.remove("data") {
                let brief = ATTRIBUTABLE.contains(&name);
                let data = with_only(data, |key| match key {
                    "url" | "functionName" => true,
                    _ => !brief && key != "stackTrace",
                });
                if !data.is_empty() {
                    args.insert("data".into(), Value::Object(data));
                }
            }
            (!args.is_empty()).then(|| Box::new(Value::Object(args)))
        }
        _ => None,
    };
    Some(Ev {
        name,
        ph: ph.unwrap_or_default(),
        ts,
        dur: num(fields.get("dur")).unwrap_or(0.0).max(0.0),
        pid: num(fields.get("pid")).unwrap_or(0.0),
        tid: num(fields.get("tid")).unwrap_or(0.0),
        args,
    })
}

pub struct Trace {
    pub(super) events: Vec<Ev>,
    taken: usize,
    pub(super) bytes: usize,
    limit: usize,
    pub(super) truncated: bool,
}

impl Trace {
    pub fn within(limit: usize) -> Self {
        Self {
            events: Vec::new(),
            taken: 0,
            bytes: 0,
            limit,
            truncated: false,
        }
    }

    pub fn taken(&self) -> usize {
        self.taken
    }

    pub fn absorb(&mut self, chunk: Vec<Value>) {
        for raw in chunk {
            if self.truncated || self.taken == MAX_TRACE_EVENTS {
                self.truncated = true;
                return;
            }
            self.taken += 1;
            let Some(ev) = normalized(raw) else {
                continue;
            };
            let bytes = self.bytes + ev.bytes();
            if bytes > self.limit {
                self.truncated = true;
                return;
            }
            self.bytes = bytes;
            self.events.push(ev);
        }
    }
}
