use std::collections::HashMap;

use engine::{EngineTabId, PageMessage, Services, TabCommand};
use serde_json::{Value, json};

use crate::coordinator::AppCoordinator;
use crate::webkit::notifications::WebNote;

pub const WIRE_PREFIX: &str = "cr-n";
pub const KEPT: usize = 500;
const MAX_ID: usize = 128;
const MAX_TITLE: usize = 1024;
const MAX_BODY: usize = 4096;
const MAX_TAG: usize = 1024;
const MAX_ICON: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageNote {
    pub id: String,
    pub title: String,
    pub body: String,
    pub icon: Option<String>,
    pub tag: String,
    pub silent: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Sender {
    tab: EngineTabId,
    frame: String,
    id: String,
}

#[derive(Default)]
pub(crate) struct Book {
    by_wire: HashMap<String, Sender>,
    by_sender: HashMap<Sender, String>,
    sequence: u64,
}

impl Book {
    fn remember(&mut self, sender: Sender) -> String {
        if self.by_wire.len() >= KEPT {
            self.by_wire.clear();
            self.by_sender.clear();
        }
        if let Some(wire) = self.by_sender.remove(&sender) {
            self.by_wire.remove(&wire);
        }
        self.sequence += 1;
        let wire = format!("{WIRE_PREFIX}{}-{}", std::process::id(), self.sequence);
        self.by_wire.insert(wire.clone(), sender.clone());
        self.by_sender.insert(sender, wire.clone());
        wire
    }

    fn forget(&mut self, wire: &str) -> Option<Sender> {
        let sender = self.by_wire.remove(wire)?;
        self.by_sender.remove(&sender);
        Some(sender)
    }

    fn forget_tab(&mut self, tab: EngineTabId) {
        self.by_wire.retain(|_, sender| sender.tab != tab);
        self.by_sender.retain(|sender, _| sender.tab != tab);
    }
}

fn bounded(data: &Value, key: &str, max: usize) -> Option<String> {
    let text = data.get(key)?.as_str()?;
    (text.chars().count() <= max).then(|| text.to_owned())
}

pub fn parse(json: &str) -> Option<PageNote> {
    let data: Value = serde_json::from_str(json).ok()?;
    let id = bounded(&data, "id", MAX_ID).filter(|id| !id.is_empty())?;
    let title = bounded(&data, "title", MAX_TITLE)?;
    Some(PageNote {
        id,
        title,
        body: bounded(&data, "body", MAX_BODY).unwrap_or_default(),
        icon: bounded(&data, "icon", MAX_ICON).filter(|icon| !icon.is_empty()),
        tag: bounded(&data, "tag", MAX_TAG).unwrap_or_default(),
        silent: data.get("silent").and_then(Value::as_bool) == Some(true),
    })
}

pub fn closed_id(json: &str) -> Option<String> {
    let data: Value = serde_json::from_str(json).ok()?;
    bounded(&data, "id", MAX_ID).filter(|id| !id.is_empty())
}

pub fn web_origin(origin: Option<&str>) -> Option<&str> {
    let origin = origin?;
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))?;
    (!rest.is_empty() && !rest.contains('/')).then_some(origin)
}

pub fn allowed(settings: &Value) -> bool {
    let settings = settings
        .get("settings")
        .filter(|inner| inner.is_object())
        .unwrap_or(settings);
    settings
        .get("notifications")
        .and_then(|entry| entry.get("value"))
        .and_then(Value::as_str)
        == Some("allow")
}

pub fn is_page_wire(wire: &str) -> bool {
    wire.starts_with(WIRE_PREFIX)
}

impl AppCoordinator {
    fn with_page_notes<R>(&self, run: impl FnOnce(&mut Book) -> R) -> R {
        run(&mut self.bridge.lock().page_notes)
    }

    pub(crate) fn forget_page_notes_of(&self, tab: EngineTabId) {
        self.with_page_notes(|book| book.forget_tab(tab));
    }

    pub(crate) fn chromium_page_notification(&self, tab: EngineTabId, message: &PageMessage) {
        match message.kind.as_str() {
            "notification" => self.show_chromium_page_notification(tab, message),
            "notificationClose" => {
                let Some(id) = closed_id(&message.json) else {
                    return;
                };
                let sender = Sender {
                    tab,
                    frame: message.frame_id.clone(),
                    id,
                };
                let wire = self.with_page_notes(|book| {
                    let wire = book.by_sender.get(&sender).cloned()?;
                    book.forget(&wire);
                    Some(wire)
                });
                if let Some(wire) = wire {
                    self.close_web_notification(&wire);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn refused_page_notification(&self, tab: EngineTabId, frame: String, id: String) {
        telemetry::counts::count("page_notifications_refused_busy");
        self.send_to_notification_sender(Sender { tab, frame, id }, "close");
    }

    fn show_chromium_page_notification(&self, engine_tab: EngineTabId, message: &PageMessage) {
        let Some(note) = parse(&message.json) else {
            return;
        };
        let Some(origin) = web_origin(message.origin.as_deref()).map(str::to_owned) else {
            return;
        };
        let Some(tab) = self.state_tab(engine_tab) else {
            return;
        };
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let sender = Sender {
            tab: engine_tab,
            frame: message.frame_id.clone(),
            id: note.id.clone(),
        };
        let wire = self.with_page_notes(|book| book.remember(sender.clone()));
        let (Some(engine), Some(dir)) =
            (self.engine(), self.service_profile_dir(&listed.profile_id))
        else {
            self.refuse_page_notification(&wire);
            return;
        };
        let reply = Services::new(engine.as_ref(), &dir)
            .sites()
            .settings(&origin);
        let me = self.weak();
        self.spawn(async move {
            let settings = reply.await.unwrap_or(Value::Null);
            let Some(me) = me.upgrade() else {
                return;
            };
            let current = me.with_page_notes(|book| book.by_wire.get(&wire).cloned());
            if current.as_ref() != Some(&sender) {
                return;
            }
            if !allowed(&settings) {
                me.refuse_page_notification(&wire);
                return;
            }
            me.show_web_notification(
                &tab,
                WebNote {
                    wire,
                    title: note.title,
                    body: note.body,
                    icon: note.icon,
                    tag: note.tag,
                    silent: note.silent,
                    origin,
                },
            );
        });
    }

    fn refuse_page_notification(&self, wire: &str) {
        self.act_on_chromium_page_notification(wire, "close");
    }

    pub(crate) fn act_on_chromium_page_notification(&self, wire: &str, action: &str) -> bool {
        if !is_page_wire(wire) {
            return false;
        }
        let action = if action == "click" { "click" } else { "close" };
        let sender = self.with_page_notes(|book| {
            if action == "click" {
                book.by_wire.get(wire).cloned()
            } else {
                book.forget(wire)
            }
        });
        if let Some(sender) = sender {
            self.send_to_notification_sender(sender, action);
        }
        true
    }

    fn send_to_notification_sender(&self, sender: Sender, action: &str) {
        let Some(engine) = self.engine() else {
            return;
        };
        let json = json!({ "id": sender.id, "action": action }).to_string();
        let command = if sender.frame.is_empty() {
            TabCommand::CallPage {
                kind: "notification".into(),
                json,
            }
        } else {
            TabCommand::CallFrame {
                frame: sender.frame,
                kind: "notification".into(),
                json,
            }
        };
        if let Err(problem) = engine.tab_command(sender.tab, command) {
            log::debug!("a page notification {action} didn't reach its page: {problem}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_notifications_are_checked_before_they_are_shown() {
        let note =
            parse(r#"{"id":"f:1","title":"Hi","body":"there","icon":"","tag":"t","silent":true}"#)
                .expect("a notification");
        assert_eq!(note.id, "f:1");
        assert_eq!(note.icon, None);
        assert!(note.silent);
        for hostile in [
            "",
            "null",
            "[]",
            r#"{"title":"no id"}"#,
            r#"{"id":"","title":"x"}"#,
            r#"{"id":"x"}"#,
            r#"{"id":7,"title":"x"}"#,
        ] {
            assert_eq!(parse(hostile), None, "{hostile}");
        }
        let long_id = json!({ "id": "x".repeat(129), "title": "x" }).to_string();
        assert_eq!(parse(&long_id), None);
        let long_title = json!({ "id": "x", "title": "x".repeat(1025) }).to_string();
        assert_eq!(parse(&long_title), None);
        let huge_icon =
            json!({ "id": "x", "title": "x", "icon": "x".repeat(MAX_ICON + 1) }).to_string();
        assert_eq!(parse(&huge_icon).and_then(|n| n.icon), None);
        assert_eq!(web_origin(Some("https://a.com")), Some("https://a.com"));
        assert_eq!(
            web_origin(Some("http://a.com:8080")),
            Some("http://a.com:8080")
        );
        for hostile in [
            None,
            Some("null"),
            Some("file://"),
            Some("https://"),
            Some("chrome://x"),
            Some("https://a.com/x"),
        ] {
            assert_eq!(web_origin(hostile), None, "{hostile:?}");
        }
        assert!(allowed(
            &json!({"settings": {"notifications": {"value": "allow"}}})
        ));
        assert!(!allowed(
            &json!({"settings": {"notifications": {"value": "ask"}}})
        ));
        assert!(!allowed(&Value::Null));
    }

    #[test]
    fn wires_map_back_to_their_frame_and_forget_closed_tabs() {
        let mut book = Book::default();
        let tab = EngineTabId::from_raw(4).expect("tab");
        let sender = Sender {
            tab,
            frame: "1:2".into(),
            id: "n1".into(),
        };
        let wire = book.remember(sender.clone());
        assert!(is_page_wire(&wire));
        assert!(!is_page_wire("wk-n1-2"));
        assert_eq!(book.by_wire.get(&wire), Some(&sender));
        let again = book.remember(sender);
        assert_ne!(again, wire);
        assert!(!book.by_wire.contains_key(&wire));
        book.forget_tab(tab);
        assert!(book.by_wire.is_empty() && book.by_sender.is_empty());
        for n in 0..KEPT + 3 {
            book.remember(Sender {
                tab,
                frame: String::new(),
                id: n.to_string(),
            });
        }
        assert!(book.by_wire.len() <= KEPT);
    }
}
