use std::sync::{Mutex, MutexGuard, OnceLock};

use serde_json::{Map, Value, json};

pub type EventSink = fn(&'static str, Map<String, Value>);

pub const MAX_HELD: usize = 16;

static SINK: OnceLock<EventSink> = OnceLock::new();
static HELD: Mutex<Held> = Mutex::new(Held {
    events: Vec::new(),
    dropped: 0,
});

fn held() -> MutexGuard<'static, Held> {
    HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct Held {
    events: Vec<(&'static str, Map<String, Value>)>,
    dropped: u64,
}

pub fn note_top_apps_sharing(event: &'static str, props: Map<String, Value>) {
    if let Some(sink) = SINK.get() {
        sink(event, props);
        return;
    }
    let mut held = held();
    if held.events.len() < MAX_HELD {
        held.events.push((event, props));
    } else {
        held.dropped += 1;
    }
}

pub fn release_top_apps_sharing(sink: EventSink) {
    if SINK.set(sink).is_err() {
        return;
    }
    let (events, dropped) = {
        let mut held = held();
        (
            std::mem::take(&mut held.events),
            std::mem::take(&mut held.dropped),
        )
    };
    for (event, props) in events {
        sink(event, props);
    }
    if dropped > 0 {
        let mut props = Map::new();
        props.insert("dropped".into(), json!(dropped));
        sink("top_apps_sharing_dropped", props);
    }
}

pub fn held_top_apps_sharing() -> Vec<(&'static str, Map<String, Value>)> {
    held().events.clone()
}
