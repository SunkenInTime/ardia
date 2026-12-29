use std::sync::Arc;

use serde_json::{Value, json};

pub const WEBKIT_STYLE_MARK: &str = "data-ardia-plugin-style";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rule {
    pub matches: Vec<String>,
    pub exclude_matches: Vec<String>,
    pub all_frames: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebKitScript {
    pub source: String,
    pub at_start: bool,
    pub main_world: bool,
    pub all_frames: bool,
    pub style: bool,
}

pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
pub const MAX_TOPIC_BYTES: usize = 128;
pub const FRAME_HANDLER: &str = "ardiaPluginFrames";
pub const FRAME_SIGNAL: &str = "frame";
pub const BRIDGE_SIGNAL: &str = "bridge";

pub fn frame_register_js() -> String {
    format!(
        "(() => {{\n  const handlers = globalThis.webkit && globalThis.webkit.messageHandlers;\n  const port = handlers && handlers[{handler}];\n  if (port) port.postMessage({signal}).catch(() => {{}});\n}})();\n",
        handler = literal(&Value::from(FRAME_HANDLER)),
        signal = literal(&Value::from(FRAME_SIGNAL)),
    )
}

pub const HANDLER_NAME: &str = "ardiaPluginBridge";
pub const DELIVER: &str = "__ardiaPluginBridgeDeliver";
pub const MAX_PENDING: usize = 256;
pub const MAX_FRAMES: usize = 256;
pub const STOPPED: &str = "the plugin stopped before it answered";

pub type Inbound = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Clone, Default)]
pub struct WebKitPlan {
    pub scripts: Vec<WebKitScript>,
    pub allow_private: bool,
    pub inbound: Option<Inbound>,
    pub generation: u64,
    pub bridge_frames: Vec<Rule>,
}

impl WebKitPlan {
    pub fn cleared(generation: u64) -> WebKitPlan {
        WebKitPlan {
            generation,
            ..WebKitPlan::default()
        }
    }

    pub fn is_cleared(&self) -> bool {
        self.scripts.is_empty() && self.inbound.is_none()
    }
}

#[derive(Default)]
pub struct Fence {
    latest: std::collections::BTreeMap<String, (u64, bool)>,
}

impl Fence {
    pub fn admit(&mut self, owner: &str, generation: u64, clear: bool) -> bool {
        let admitted = match self.latest.get(owner) {
            None => true,
            Some(&(seen, _)) if generation > seen => true,
            Some(&(seen, cleared)) if generation == seen => clear || !cleared,
            Some(_) => false,
        };
        if admitted {
            self.latest.insert(owner.to_owned(), (generation, clear));
        }
        admitted
    }
}

pub fn admits(private: bool, allow_private: bool) -> bool {
    !private || allow_private
}

pub fn world_name(owner: &str) -> String {
    format!("ardia-{owner}")
}

pub fn owner_of_world(world: &str) -> Option<&str> {
    world
        .strip_prefix("ardia-")
        .filter(|owner| owner.starts_with("plugin:"))
}

pub fn literal(value: &Value) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "null".into())
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub fn shim_js(plugin_id: &str) -> String {
    let plugin = literal(&Value::String(plugin_id.to_owned()));
    let handler = literal(&Value::String(HANDLER_NAME.to_owned()));
    let deliver = literal(&Value::String(DELIVER.to_owned()));
    format!(
        r#"(() => {{
  if (globalThis.ardiaPluginBridge) return;
  const handlers = globalThis.webkit && globalThis.webkit.messageHandlers;
  const port = handlers && handlers[{handler}];
  if (!port) return;
  const listeners = new Map();
  const deliver = (topic, payload) => {{
    for (const key of [topic, "*"]) {{
      for (const listener of listeners.get(key) || []) {{
        try {{ listener(payload, {{ topic, source: "plugin" }}); }} catch (error) {{ console.error(error); }}
      }}
    }}
  }};
  const on = (topic, listener) => {{
    const key = String(topic);
    if (typeof listener !== "function") throw new TypeError("handler must be a function");
    listeners.set(key, [...(listeners.get(key) || []), listener]);
    return () => listeners.set(key, (listeners.get(key) || []).filter((known) => known !== listener));
  }};
  const post = (type, topic, payload) => port.postMessage(JSON.stringify({{ type, topic: String(topic), payload: payload === undefined ? null : payload }}));
  const api = Object.freeze({{
    pluginId: {plugin},
    send: (topic, payload) => {{ post("send", topic, payload).catch(() => {{}}); }},
    request: (topic, payload) => post("request", topic, payload).then((text) => JSON.parse(text)),
    on,
  }});
  Object.defineProperty(globalThis, {deliver}, {{ value: (frame) => {{
    if (frame && frame.type === "message") deliver(String(frame.topic), frame.payload);
  }} }});
  globalThis.ardiaPluginBridge = api;
  globalThis.__ardiaPlugin = api;
}})();
"#
    )
}

pub fn shim_script(plugin_id: &str) -> WebKitScript {
    WebKitScript {
        source: shim_js(plugin_id),
        at_start: true,
        main_world: false,
        all_frames: true,
        style: false,
    }
}

pub fn style_sync_js(owner: &str, scripts: &[WebKitScript]) -> String {
    let owner = literal(&Value::String(owner.to_owned()));
    let mark = literal(&Value::String(WEBKIT_STYLE_MARK.to_owned()));
    let mut out = format!(
        "(() => {{\n  const mark = {mark};\n  for (const old of document.querySelectorAll(\"style[\" + mark + \"]\")) {{\n    if (old.getAttribute(mark) === {owner}) old.remove();\n  }}\n}})();\n"
    );
    for script in scripts.iter().filter(|script| script.style) {
        out.push_str(&script.source);
    }
    out
}

pub fn subframe_styles(scripts: &[WebKitScript]) -> Vec<WebKitScript> {
    scripts
        .iter()
        .filter(|script| script.style && script.all_frames)
        .cloned()
        .collect()
}

pub fn deliver_js(frame: &Value) -> String {
    let deliver = literal(&Value::String(DELIVER.to_owned()));
    format!(
        "(() => {{ const deliver = globalThis[{deliver}]; if (typeof deliver === \"function\") deliver({}); }})();",
        literal(frame)
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageFrame {
    pub request: bool,
    pub topic: String,
    pub payload: Value,
}

impl PageFrame {
    pub fn to_bridge(&self, id: Option<u64>) -> Value {
        let mut frame = json!({
            "type": if self.request { "request" } else { "send" },
            "topic": self.topic,
            "payload": self.payload,
            "source": "content",
        });
        if let Some(id) = id {
            frame["id"] = json!(id);
        }
        frame
    }
}

pub fn page_frame(text: &str) -> Result<PageFrame, String> {
    if text.len() > MAX_MESSAGE_BYTES {
        return Err(format!(
            "a bridge message holds at most {} KB",
            MAX_MESSAGE_BYTES / 1024
        ));
    }
    let frame: Value =
        serde_json::from_str(text).map_err(|_| "a bridge message must be JSON".to_owned())?;
    let request = match frame.get("type").and_then(Value::as_str) {
        Some("send") => false,
        Some("request") => true,
        _ => return Err("a bridge message is a send or a request".into()),
    };
    let topic = frame
        .get("topic")
        .and_then(Value::as_str)
        .filter(|topic| {
            !topic.is_empty()
                && topic.len() <= MAX_TOPIC_BYTES
                && !topic.chars().any(char::is_control)
        })
        .ok_or_else(|| format!("topic must be 1 to {MAX_TOPIC_BYTES} bytes"))?;
    Ok(PageFrame {
        request,
        topic: topic.to_owned(),
        payload: frame.get("payload").cloned().unwrap_or(Value::Null),
    })
}

pub enum Answer {
    Ok(String),
    Err(String),
}

pub fn response_of(frame: &Value) -> Option<(u64, Answer)> {
    if frame.get("type").and_then(Value::as_str) != Some("response") {
        return None;
    }
    let id = frame.get("id").and_then(Value::as_u64)?;
    let answer = if frame.get("ok").and_then(Value::as_bool) == Some(true) {
        Answer::Ok(literal(frame.get("payload").unwrap_or(&Value::Null)))
    } else {
        Answer::Err(
            frame
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("the plugin refused the request")
                .to_owned(),
        )
    };
    Some((id, answer))
}

pub fn tracks_frames(scripts: &[WebKitScript]) -> bool {
    let tracker = frame_register_js();
    scripts
        .iter()
        .any(|script| !script.style && script.source == tracker)
}

pub fn message_targets<W: Clone + PartialEq, F: Clone>(
    views: &[(W, bool)],
    frames: &[(W, F)],
) -> Vec<(W, Option<F>)> {
    let admitted = |web: &W| views.iter().any(|(known, ok)| *ok && known == web);
    views
        .iter()
        .filter(|(_, ok)| *ok)
        .map(|(web, _)| (web.clone(), None))
        .chain(
            frames
                .iter()
                .filter(|(web, _)| admitted(web))
                .map(|(web, frame)| (web.clone(), Some(frame.clone()))),
        )
        .collect()
}

pub fn frame_matches(rules: &[Rule], href: &str) -> bool {
    rules
        .iter()
        .any(|rule| super::url_match::matches_url(&rule.matches, &rule.exclude_matches, href))
}

struct Frames<T> {
    styled: Vec<T>,
    bridged: Vec<T>,
}

impl<T> Default for Frames<T> {
    fn default() -> Self {
        Frames {
            styled: Vec::new(),
            bridged: Vec::new(),
        }
    }
}

fn add_capped<T>(frames: &mut Vec<T>, frame: T, alive: &impl Fn(&T) -> bool) {
    frames.retain(|known| alive(known));
    if frames.len() >= MAX_FRAMES {
        frames.remove(0);
    }
    frames.push(frame);
}

pub struct FrameBook<T> {
    owners: std::collections::BTreeMap<String, Frames<T>>,
}

impl<T> Default for FrameBook<T> {
    fn default() -> Self {
        FrameBook {
            owners: std::collections::BTreeMap::new(),
        }
    }
}

impl<T: Clone> FrameBook<T> {
    pub fn register(
        &mut self,
        owner: &str,
        frame: T,
        signal: &str,
        bridge_rules: Option<&[Rule]>,
        href: &str,
        alive: impl Fn(&T) -> bool,
    ) {
        if signal == FRAME_SIGNAL {
            return self.note(owner, frame, false, alive);
        }
        let bridged =
            signal == BRIDGE_SIGNAL && bridge_rules.is_some_and(|rules| frame_matches(rules, href));
        if bridged {
            let frames = self.owners.entry(owner.to_owned()).or_default();
            add_capped(&mut frames.bridged, frame, &alive);
        }
    }

    pub fn note(&mut self, owner: &str, frame: T, bridged: bool, alive: impl Fn(&T) -> bool) {
        let frames = self.owners.entry(owner.to_owned()).or_default();
        if bridged {
            add_capped(&mut frames.bridged, frame.clone(), &alive);
        }
        add_capped(&mut frames.styled, frame, &alive);
    }

    pub fn live(&mut self, owner: &str, alive: impl Fn(&T) -> bool) -> Vec<T> {
        let Some(frames) = self.owners.get_mut(owner) else {
            return Vec::new();
        };
        frames.styled.retain(|known| alive(known));
        frames.styled.clone()
    }

    pub fn bridged(&mut self, owner: &str, alive: impl Fn(&T) -> bool) -> Vec<T> {
        let Some(frames) = self.owners.get_mut(owner) else {
            return Vec::new();
        };
        frames.bridged.retain(|known| alive(known));
        frames.bridged.clone()
    }

    pub fn keep(&mut self, owner: &str, tracking: bool) {
        if !tracking {
            self.owners.remove(owner);
        }
    }
}
