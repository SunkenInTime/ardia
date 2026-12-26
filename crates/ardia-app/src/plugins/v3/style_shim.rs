use serde_json::{Value, json};

use super::scripts::{LiveStyle, WEBKIT_STYLE_ID, WEBKIT_STYLE_MARK};
use super::url_match;

pub const STYLE_FILE: &str = "ardia_bridge/style.js";
pub const STYLE_WORKER_FILE: &str = "ardia_bridge/styles.js";
pub const STYLE_PORT: &str = "ardia-plugin-styles";
pub const STYLE_KEY: &str = "__ardiaPluginStyles";
pub const STYLE_CHECK_MS: u32 = 1000;
pub use ardia_webkit::plugin_bridge::{
    BRIDGE_SIGNAL, FRAME_HANDLER, FRAME_SIGNAL, frame_register_js,
};

fn text(value: &str) -> String {
    super::bridge_shim::literal(&Value::String(value.to_owned()))
}

pub fn style_file(id: &str) -> String {
    format!("css/{id}.js")
}

pub fn content_js(owner: &str) -> String {
    format!(
        r#"(() => {{
  const key = Symbol.for({key});
  if (globalThis[key]) return;
  const mark = {mark};
  const idMark = {id_mark};
  const owner = {owner};
  const shown = new Map();
  const removeAll = () => {{
    for (const element of shown.values()) element.remove();
    shown.clear();
  }};
  const put = (id, css) => {{
    let element = shown.get(id);
    if (!element || !element.isConnected) {{
      element = document.createElement("style");
      element.setAttribute(mark, owner);
      element.setAttribute(idMark, id);
      shown.set(id, element);
      (document.head || document.documentElement).appendChild(element);
    }}
    element.textContent = css;
  }};
  const drop = (id) => {{
    const element = shown.get(id);
    if (element) element.remove();
    shown.delete(id);
  }};
  const alive = () => {{
    try {{ return Boolean(chrome.runtime && chrome.runtime.id); }} catch (error) {{ return false; }}
  }};
  const watch = () => {{
    const timer = setInterval(() => {{
      if (alive()) return;
      clearInterval(timer);
      removeAll();
    }}, {check});
  }};
  try {{
    const port = chrome.runtime.connect({{ name: {port} }});
    port.onMessage.addListener((message) => {{
      if (!message || typeof message !== "object") return;
      if (message.type === "style" && shown.has(message.id)) put(String(message.id), String(message.css));
      if (message.type === "unstyle") drop(String(message.id));
    }});
    port.onDisconnect.addListener(() => {{
      if (alive()) watch();
      else removeAll();
    }});
  }} catch (error) {{
    watch();
  }}
  Object.defineProperty(globalThis, key, {{ value: Object.freeze({{ put, drop, removeAll }}) }});
}})();
"#,
        key = text(STYLE_KEY),
        mark = text(WEBKIT_STYLE_MARK),
        id_mark = text(WEBKIT_STYLE_ID),
        owner = text(owner),
        port = text(STYLE_PORT),
        check = STYLE_CHECK_MS,
    )
}

pub fn apply_js(style: &LiveStyle) -> String {
    format!(
        "(() => {{\n  const styles = globalThis[Symbol.for({key})];\n  if (!styles) return;\n  if ({test}) styles.put({id}, {css});\n  else styles.drop({id});\n}})();\n",
        key = text(STYLE_KEY),
        test = url_match::test_js(&style.rule.matches, &style.rule.exclude_matches),
        id = text(&style.id),
        css = text(&style.css),
    )
}

pub const STYLE_PERMISSIONS: [&str; 2] = ["scripting", "webNavigation"];

pub fn worker_js(styles: &[LiveStyle]) -> String {
    let table: Vec<Value> = styles
        .iter()
        .map(|style| {
            json!({
                "include": url_match::compiled(&style.rule.matches),
                "exclude": url_match::compiled(&style.rule.exclude_matches),
                "allFrames": style.rule.all_frames,
                "files": [STYLE_FILE, style_file(&style.id)],
            })
        })
        .collect();
    format!(
        r##"(() => {{
  const table = {table};
  const portName = {port};
  const match = {matcher};
  const wants = (style, frame) => {{
    if (!frame || typeof frame.frameId !== "number" || typeof frame.url !== "string") return false;
    if (frame.frameId !== 0 && !style.allFrames) return false;
    const href = frame.url.split("#")[0];
    return match(style.include, href) && !match(style.exclude, href);
  }};
  chrome.runtime.onConnect.addListener((port) => {{
    if (port.name !== portName || (port.sender && port.sender.id !== chrome.runtime.id)) return;
    port.onMessage.addListener(() => {{}});
  }});
  const restyle = async () => {{
    let tabs = [];
    try {{ tabs = await chrome.tabs.query({{}}); }} catch (error) {{ return; }}
    for (const tab of tabs) {{
      if (typeof tab.id !== "number") continue;
      let frames = [];
      try {{ frames = (await chrome.webNavigation.getAllFrames({{ tabId: tab.id }})) || []; }} catch (error) {{ continue; }}
      for (const style of table) {{
        for (const frame of frames) {{
          if (!wants(style, frame)) continue;
          try {{
            await chrome.scripting.executeScript({{ target: {{ tabId: tab.id, frameIds: [frame.frameId] }}, files: style.files }});
          }} catch (error) {{}}
        }}
      }}
    }}
  }};
  chrome.runtime.onInstalled.addListener(() => {{ restyle(); }});
}})();
"##,
        table = super::bridge_shim::literal(&Value::Array(table)),
        port = text(STYLE_PORT),
        matcher = url_match::MATCHER_JS,
    )
}

pub const BRIDGE_FLAG: &str = "__ardiaPluginBridgeFrame";

pub fn bridge_register_js() -> String {
    format!(
        "if (!globalThis[{flag}] && globalThis.top !== globalThis) {{\n  Object.defineProperty(globalThis, {flag}, {{ value: true }});\n  const handlers = globalThis.webkit && globalThis.webkit.messageHandlers;\n  const port = handlers && handlers[{handler}];\n  if (port) port.postMessage({signal}).catch(() => {{}});\n}}\n",
        flag = text(BRIDGE_FLAG),
        handler = text(FRAME_HANDLER),
        signal = text(BRIDGE_SIGNAL),
    )
}
