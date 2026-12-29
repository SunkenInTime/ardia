use std::io::{self, Write};

use serde_json::{Value, json};

pub const TRANSPORT_LOSS: &str = "Ardia.transportLoss";
const TRACE_DONE: &str = "Tracing.tracingComplete";

#[derive(Clone, Copy)]
pub struct Limits {
    pub events: usize,
    pub bytes: usize,
    pub kept_for_trace_end: usize,
}

pub const INSPECTION: Limits = Limits {
    events: 20_000,
    bytes: 64 * 1024 * 1024,
    kept_for_trace_end: 4 * 1024,
};

struct HeldEvent {
    method: Box<str>,
    params: Box<str>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loss {
    dropped: u64,
    uncounted: bool,
}

impl Loss {
    pub fn told_by(params: &Value) -> Self {
        let dropped = params["dropped"].as_u64();
        Self {
            dropped: dropped.unwrap_or(0),
            uncounted: dropped.is_none(),
        }
    }

    pub fn add(&mut self, other: Self) {
        self.dropped = self.dropped.saturating_add(other.dropped);
        self.uncounted |= other.uncounted;
    }

    pub fn mark(self, answer: &mut Value) {
        if self != Self::default() {
            answer["truncated"] = json!(true);
            answer["eventsDropped"] = self.count();
        }
    }

    fn count(self) -> Value {
        (!self.uncounted).then_some(self.dropped).into()
    }

    fn event(self) -> Option<(String, Value)> {
        (self != Self::default()).then(|| {
            (
                TRANSPORT_LOSS.to_owned(),
                json!({ "dropped": self.count() }),
            )
        })
    }
}

pub struct HeldEvents {
    limits: Limits,
    events: Vec<HeldEvent>,
    bytes: usize,
    lost: Loss,
}

impl Default for HeldEvents {
    fn default() -> Self {
        Self::within(INSPECTION)
    }
}

impl HeldEvents {
    pub fn within(limits: Limits) -> Self {
        Self {
            limits,
            events: Vec::new(),
            bytes: 0,
            lost: Loss::default(),
        }
    }

    pub fn lose(&mut self, dropped: u64) {
        self.lost.dropped = self.lost.dropped.saturating_add(dropped);
    }

    pub fn lose_uncounted(&mut self) {
        self.lost.uncounted = true;
    }

    pub fn hold(&mut self, method: &str, params: &Value) {
        let (slots, bytes) = if method == TRACE_DONE {
            (self.limits.events, self.limits.bytes)
        } else {
            (
                self.limits.events - 1,
                self.limits.bytes - self.limits.kept_for_trace_end,
            )
        };
        let envelope = std::mem::size_of::<HeldEvent>() + method.len();
        let written = bytes
            .checked_sub(self.bytes + envelope)
            .filter(|_| self.events.len() < slots)
            .and_then(|room| written_within(params, room));
        let Some(params) = written else {
            return self.lose(1);
        };
        self.bytes += envelope + params.len();
        self.events.push(HeldEvent {
            method: method.into(),
            params,
        });
    }

    pub fn take(&mut self) -> Taken {
        Taken(std::mem::replace(self, Self::within(self.limits)))
    }
}

pub type Events = Vec<(String, Value)>;

#[must_use]
pub struct Taken(HeldEvents);

impl Taken {
    pub async fn read(self) -> Events {
        self.read_with(parsed).await
    }

    pub fn each(self, mut event: impl FnMut(Box<str>, Value)) -> Loss {
        let mut held = self.0;
        for HeldEvent { method, params } in std::mem::take(&mut held.events) {
            match serde_json::from_str(&params) {
                Ok(params) => event(method, params),
                Err(_) => held.lose(1),
            }
        }
        held.lost
    }

    async fn read_with(self, parse: fn(HeldEvents) -> Events) -> Events {
        let held = self.0;
        let mut all_lost = held.lost;
        if held.events.is_empty() {
            return all_lost.event().into_iter().collect();
        }
        all_lost.dropped = all_lost.dropped.saturating_add(held.events.len() as u64);
        let (send, receive) = futures::channel::oneshot::channel();
        let job = move || {
            let _ = send.send(parse(held));
        };
        #[cfg(test)]
        let job = tests::gated(job);
        let token = crate::counted::token();
        if let Err(problem) = crate::counted::thread_under("ardia-devtools-events", token, job) {
            log::warn!("held DevTools events couldn't be read: {problem}");
        }
        receive
            .await
            .unwrap_or_else(|_| all_lost.event().into_iter().collect())
    }
}

fn parsed(held: HeldEvents) -> Events {
    let mut events = Vec::with_capacity(held.events.len() + 1);
    let lost = Taken(held).each(|method, params| events.push((method.into(), params)));
    events.extend(lost.event());
    events
}

struct Room {
    text: Vec<u8>,
    left: usize,
}

impl Write for Room {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.left = self
            .left
            .checked_sub(bytes.len())
            .ok_or(io::ErrorKind::StorageFull)?;
        self.text.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn written_within(value: &Value, left: usize) -> Option<Box<str>> {
    let mut room = Room {
        text: Vec::new(),
        left,
    };
    serde_json::to_writer(&mut room, value).ok()?;
    String::from_utf8(room.text)
        .ok()
        .map(String::into_boxed_str)
}

#[cfg(test)]
pub mod tests;
