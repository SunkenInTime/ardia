use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::Value;

use crate::error::EngineError;
use crate::reply::Reply;
use crate::types::EngineTabId;

#[derive(Clone, Debug, PartialEq)]
pub enum HeldKind {
    Service {
        name: String,
        profile_dir: String,
        args: Value,
    },
    Evaluate {
        tab: EngineTabId,
        code: String,
    },
    DevTools {
        tab: EngineTabId,
        method: String,
    },
    LoadProfile {
        folder: String,
    },
}

impl HeldKind {
    pub fn service(name: &str, profile_dir: &str, args_json: &str) -> Self {
        Self::Service {
            name: name.to_owned(),
            profile_dir: profile_dir.to_owned(),
            args: serde_json::from_str(args_json).unwrap_or(Value::Null),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Service { name, .. } => name.clone(),
            Self::Evaluate { tab, .. } => format!("evaluate@{}", tab.get()),
            Self::DevTools { tab, method } => format!("{method}@{}", tab.get()),
            Self::LoadProfile { folder } => format!("load_profile@{folder}"),
        }
    }

    pub fn service_name(&self) -> Option<&str> {
        match self {
            Self::Service { name, .. } => Some(name),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HeldReply {
    pub id: u64,
    pub kind: HeldKind,
}

type Matcher = Arc<dyn Fn(&HeldKind) -> bool + Send + Sync>;
type Settle = Box<dyn FnOnce(bool) + Send>;

#[derive(Default)]
struct GateState {
    matcher: Option<Matcher>,
    next: u64,
    held: Vec<(HeldReply, Settle)>,
    released: Vec<HeldReply>,
}

#[derive(Default)]
pub struct ReplyGate {
    state: Mutex<GateState>,
}

impl ReplyGate {
    pub fn hold(&self, matcher: impl Fn(&HeldKind) -> bool + Send + Sync + 'static) {
        self.state.lock().matcher = Some(Arc::new(matcher));
    }

    pub fn hold_services(&self, names: &[&str]) {
        let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        self.hold(move |kind| {
            kind.service_name()
                .is_some_and(|name| names.iter().any(|n| n == name))
        });
    }

    pub fn stop_holding(&self) {
        self.state.lock().matcher = None;
    }

    pub fn pass<T: Send + 'static>(&self, kind: HeldKind, mut reply: Reply<T>) -> Reply<T> {
        let matcher = self.state.lock().matcher.clone();
        if !matcher.is_some_and(|matches| matches(&kind)) {
            return reply;
        }
        let Some(result) = reply.try_take() else {
            return reply;
        };
        let (responder, waiting) = Reply::channel();
        let settle: Settle = Box::new(move |deliver| {
            if deliver {
                responder.send(result);
            } else {
                responder.send(Err(EngineError::Cancelled));
            }
        });
        let mut state = self.state.lock();
        state.next += 1;
        let held = HeldReply {
            id: state.next,
            kind,
        };
        state.held.push((held, settle));
        waiting
    }

    pub fn held(&self) -> Vec<HeldReply> {
        self.state
            .lock()
            .held
            .iter()
            .map(|(held, _)| held.clone())
            .collect()
    }

    pub fn released(&self) -> Vec<HeldReply> {
        self.state.lock().released.clone()
    }

    fn take(&self, id: u64) -> Option<Settle> {
        let mut state = self.state.lock();
        let at = state.held.iter().position(|(held, _)| held.id == id)?;
        let (held, settle) = state.held.remove(at);
        state.released.push(held);
        Some(settle)
    }

    pub fn release(&self, id: u64) -> bool {
        self.take(id).map(|settle| settle(true)).is_some()
    }

    pub fn cancel(&self, id: u64) -> bool {
        self.take(id).map(|settle| settle(false)).is_some()
    }

    pub fn release_all(&self) -> usize {
        let mut released = 0;
        while let Some(id) = self.held().first().map(|held| held.id) {
            self.release(id);
            released += 1;
        }
        released
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_replies_wait_until_released_in_the_chosen_order() {
        let gate = ReplyGate::default();
        gate.hold_services(&["a", "b"]);
        let mut first = gate.pass(HeldKind::service("a", "", "{}"), Reply::ok(1));
        let mut second = gate.pass(HeldKind::service("b", "", "{}"), Reply::ok(2));
        let mut free = gate.pass(HeldKind::service("c", "", "{}"), Reply::ok(3));
        assert_eq!(free.try_take().map(Result::ok), Some(Some(3)));
        assert!(first.try_take().is_none());
        let held = gate.held();
        assert_eq!(held.len(), 2);
        assert!(gate.release(held[1].id));
        assert_eq!(second.try_take().map(Result::ok), Some(Some(2)));
        assert!(first.try_take().is_none());
        assert!(gate.cancel(held[0].id));
        assert!(matches!(
            first.try_take(),
            Some(Err(EngineError::Cancelled))
        ));
        assert!(gate.held().is_empty());
        assert_eq!(gate.released().len(), 2);
    }
}
