use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::{Value, json};

use super::bridge_shim;
use super::fake_engine::config;
use super::scripts::{ScriptSet, parse_script, parse_style};
use super::style_shim;
use super::webkit_bridge::{FrameBook, tracks_frames};

pub fn run_node(program: &str, args: &[&Path]) -> String {
    let output = std::process::Command::new("node")
        .arg("-e")
        .arg(program)
        .args(args)
        .output()
        .expect("node runs the generated scripts");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

const PAGE_RUN: &str = r#"
const vm = require("node:vm");
const fs = require("node:fs");
const plan = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
const posted = [];
const listeners = [];
const connected = [];
const world = (chrome) => {
  const context = vm.createContext({ setTimeout, console, chrome });
  context.postMessage = (data) => posted.push(JSON.parse(JSON.stringify(data)));
  context.addEventListener = (kind) => listeners.push(kind);
  vm.runInContext("globalThis.window = globalThis;", context);
  return context;
};
const page = world(undefined);
const seen = [];
page.report = (value) => seen.push(value);
for (const step of plan.page) vm.runInContext(step.source, page, { filename: step.file });
const isolated = [];
for (const step of plan.isolated) {
  const port = { onMessage: { addListener() {} }, onDisconnect: { addListener() {} }, postMessage: (message) => connected.push({ scope: step.scope, message }) };
  const chrome = { runtime: { id: step.scope, connect: () => port } };
  const context = world(chrome);
  vm.runInContext(step.source, context, { filename: step.file });
  vm.runInContext("ardiaPluginBridge.send('hello', 1)", context);
  isolated.push(vm.runInContext("ardiaPluginBridge.pluginId", context));
}
setTimeout(() => process.stdout.write(JSON.stringify({ seen, posted, listeners, connected, isolated })), 30);
"#;

fn run_worlds(page: &[(String, String)], isolated: &[(String, String)]) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("plan.json");
    let steps = |list: &[(String, String)]| -> Vec<Value> {
        list.iter()
            .map(|(scope, source)| json!({ "file": format!("{scope}.js"), "scope": scope, "source": source }))
            .collect()
    };
    let plan = json!({ "page": steps(page), "isolated": steps(isolated) });
    std::fs::write(&file, plan.to_string()).unwrap();
    serde_json::from_str(&run_node(PAGE_RUN, &[&file])).unwrap()
}

#[test]
fn main_world_scripts_never_reach_a_plugin_bridge_in_any_order() {
    let manifest = r#"{"manifest_version":3,"content_scripts":[{"matches":["https://example.com/*"],"js":["m.js"],"world":"MAIN"},{"matches":["https://example.com/*"],"js":["c.js"]}]}"#;
    let probe = r#"report([typeof globalThis.ardiaPluginBridge, typeof window.__ardiaPlugin, Object.getOwnPropertySymbols(window).filter((key) => String(key.description).includes("ardia")).length]);"#;
    let mut main = Vec::new();
    let mut isolated = Vec::new();
    for scope in ["alpha", "beta"] {
        let mut parsed = serde_json::from_str::<serde_json::Map<String, Value>>(manifest).unwrap();
        let shims: BTreeMap<String, String> = bridge_shim::patch_manifest(&mut parsed, "p", scope)
            .unwrap()
            .into_iter()
            .collect();
        let scripts = parsed["content_scripts"].as_array().unwrap();
        assert_eq!(scripts[0]["js"], json!(["m.js"]), "{scope}");
        let page: Vec<(String, String)> = scripts[0]["js"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| {
                let file = file.as_str().unwrap();
                let source = shims.get(file).cloned().unwrap_or_else(|| probe.to_owned());
                (format!("{scope}-{file}"), source)
            })
            .collect();
        main.push(page);
        isolated.push((scope.to_owned(), shims[bridge_shim::CONTENT_FILE].clone()));
    }
    let attack = "window.postMessage({ type: 'request', topic: 'steal' }, '*');".to_owned();
    for order in [[0, 1], [1, 0]] {
        let mut page: Vec<(String, String)> = Vec::new();
        for index in order {
            page.extend(main[index].iter().cloned());
        }
        page.push(("page".into(), attack.clone()));
        page.push(("page-probe".into(), probe.to_owned()));
        let ran = run_worlds(&page, &isolated);
        assert_eq!(ran["seen"].as_array().unwrap().len(), 3, "{ran}");
        for seen in ran["seen"].as_array().unwrap() {
            assert_eq!(seen, &json!(["undefined", "undefined", 0]), "{ran}");
        }
        assert_eq!(
            ran["listeners"],
            json!([]),
            "no window relay listens: {ran}"
        );
        assert_eq!(
            ran["posted"].as_array().unwrap().len(),
            1,
            "only the page's own post: {ran}"
        );
        assert_eq!(ran["isolated"], json!(["p", "p"]));
        let connected = ran["connected"].as_array().unwrap();
        assert_eq!(connected.len(), 2, "{ran}");
        for (sent, scope) in connected.iter().zip(["alpha", "beta"]) {
            assert_eq!(sent["scope"], scope, "{ran}");
            assert_eq!(sent["message"]["source"], "content", "{ran}");
            assert_ne!(sent["message"]["topic"], "steal", "{ran}");
        }
    }
}

#[test]
fn main_world_scripts_get_no_bridge_and_no_window_relay() {
    let declared = vec![
        "https://a.example/*".to_owned(),
        "https://b.example/*".to_owned(),
    ];
    let mut set = ScriptSet::default();
    for (id, site, world) in [
        ("main", "https://a.example/*", "MAIN"),
        ("iso", "https://b.example/*", "ISOLATED"),
    ] {
        let spec = json!({ "id": id, "matches": [site], "code": "1", "world": world });
        set.put_script(parse_script(&spec, Some(declared.as_slice()), id.into()).unwrap())
            .unwrap();
    }
    let files: BTreeMap<String, String> = set
        .synthesize("p", "Sink", Some(&config()))
        .into_iter()
        .collect();
    let manifest: Value = serde_json::from_str(&files["manifest.json"]).unwrap();
    let entries = manifest["content_scripts"].as_array().unwrap();
    let on = |file: &str| -> Vec<Value> {
        entries
            .iter()
            .filter(|entry| entry["js"].as_array().unwrap().iter().any(|js| js == file))
            .map(|entry| entry["matches"].clone())
            .collect()
    };
    assert_eq!(
        on(bridge_shim::CONTENT_FILE),
        vec![json!(["https://b.example/*"])]
    );
    let main = entries
        .iter()
        .find(|entry| entry["world"] == "MAIN")
        .unwrap();
    assert_eq!(main["js"], json!(["js/main/0.js"]));
    assert_eq!(entries.len(), 2, "no relay entry is added");
    assert!(
        !files
            .keys()
            .any(|file| file.contains("relay") || file.contains("main.js"))
    );
    for shim in [
        &files[bridge_shim::CONTENT_FILE],
        &files[bridge_shim::BACKGROUND_FILE],
    ] {
        assert!(!shim.contains("addEventListener(\"message\""));
        assert!(!shim.contains("window.postMessage"));
        assert!(!shim.contains("\"main\""));
    }

    let mut bundled = serde_json::from_str::<serde_json::Map<String, Value>>(
        r#"{"manifest_version":3,"content_scripts":[{"matches":["https://a.example/*"],"js":["m.js"],"world":"MAIN"},{"matches":["https://b.example/*"],"js":["c.js"]}]}"#,
    )
    .unwrap();
    let shims: BTreeMap<String, String> =
        bridge_shim::patch_manifest(&mut bundled, "p", "companion")
            .unwrap()
            .into_iter()
            .collect();
    let scripts = bundled["content_scripts"].as_array().unwrap();
    assert_eq!(scripts[0]["js"], json!(["m.js"]));
    assert_eq!(scripts[1]["js"], json!([bridge_shim::CONTENT_FILE, "c.js"]));
    assert_eq!(scripts.len(), 2);
    assert_eq!(
        shims.keys().cloned().collect::<Vec<_>>(),
        vec![
            bridge_shim::CONTENT_FILE.to_owned(),
            bridge_shim::WORKER_FILE.to_owned()
        ]
    );
    let exposing = r#"{"manifest_version":3,"web_accessible_resources":[{"resources":["ardia_bridge/content.js"],"matches":["<all_urls>"]}]}"#;
    let mut exposing = serde_json::from_str::<serde_json::Map<String, Value>>(exposing).unwrap();
    assert!(bridge_shim::patch_manifest(&mut exposing, "p", "companion").is_err());
}

const WORKER_RUN: &str = r#"
const vm = require("node:vm");
const fs = require("node:fs");
const source = fs.readFileSync(process.argv[1], "utf8");
const calls = [];
let installed = null;
const chrome = {
  runtime: { id: "x", onConnect: { addListener() {} }, onInstalled: { addListener(listener) { installed = listener; } } },
  tabs: { query: async (filter) => { calls.push({ query: filter }); return [{ id: 1 }]; } },
  webNavigation: {
    getAllFrames: async ({ tabId }) => [
      { frameId: 0, url: "https://host.example/page" },
      { frameId: 7, url: "https://iframe.example/embed#part" },
      { frameId: 9, url: "https://other.example/" },
    ],
  },
  scripting: { executeScript: async (details) => { calls.push(details); } },
};
vm.runInContext(source, vm.createContext({ chrome, console, URL }));
installed();
setTimeout(() => process.stdout.write(JSON.stringify(calls)), 50);
"#;

fn style_set() -> ScriptSet {
    let declared = vec![
        "https://host.example/*".to_owned(),
        "https://iframe.example/*".to_owned(),
    ];
    let mut set = ScriptSet::default();
    for (id, site, frames) in [
        ("frames", "https://iframe.example/*", true),
        ("top", "https://host.example/*", false),
        ("toponly", "https://iframe.example/*", false),
    ] {
        let spec = json!({ "matches": [site], "css": format!("/*{id}*/"), "allFrames": frames });
        set.put_style(parse_style(&spec, Some(declared.as_slice()), id.into()).unwrap())
            .unwrap();
    }
    set
}

#[test]
fn chromium_live_styles_reach_matching_iframes_inside_other_sites() {
    let files: BTreeMap<String, String> = style_set()
        .synthesize("p", "Sink", None)
        .into_iter()
        .collect();
    let manifest: Value = serde_json::from_str(&files["manifest.json"]).unwrap();
    assert_eq!(
        manifest["permissions"],
        json!(style_shim::STYLE_PERMISSIONS)
    );
    let dir = tempfile::tempdir().unwrap();
    let worker = dir.path().join("styles.js");
    std::fs::write(&worker, &files[style_shim::STYLE_WORKER_FILE]).unwrap();
    let calls: Vec<Value> = serde_json::from_str(&run_node(WORKER_RUN, &[&worker])).unwrap();
    assert_eq!(calls[0], json!({ "query": {} }), "every tab is checked");
    let injected: Vec<(Value, Value)> = calls[1..]
        .iter()
        .map(|call| (call["target"].clone(), call["files"][1].clone()))
        .collect();
    assert_eq!(
        injected,
        vec![
            (
                json!({ "tabId": 1, "frameIds": [7] }),
                json!(style_shim::style_file("frames"))
            ),
            (
                json!({ "tabId": 1, "frameIds": [0] }),
                json!(style_shim::style_file("top"))
            ),
        ]
    );
}

#[test]
fn webkit_tracks_frames_before_the_first_style_and_after_the_last() {
    let empty = ScriptSet::default();
    assert!(empty.webkit("plugin:p", None).is_empty());
    let tracked = empty.webkit_tracking("plugin:p", None, true);
    assert!(
        tracks_frames(&tracked),
        "views register frames with no styles yet"
    );
    assert!(
        tracked
            .iter()
            .all(|script| script.all_frames && !script.style)
    );
    assert!(tracks_frames(&style_set().webkit("plugin:p", None)));

    let alive: Arc<Mutex<BTreeSet<&str>>> = Arc::new(Mutex::new(BTreeSet::from(["iframe"])));
    let living = |frame: &&str| alive.lock().contains(frame);
    let mut book: FrameBook<&str> = FrameBook::default();
    book.note("plugin:p", "iframe", false, living);
    book.keep("plugin:p", tracks_frames(&tracked));
    assert_eq!(
        book.live("plugin:p", living),
        vec!["iframe"],
        "the first addStyle finds it"
    );
    let unstyled = empty.webkit_tracking("plugin:p", None, true);
    book.keep("plugin:p", tracks_frames(&unstyled));
    assert_eq!(
        book.live("plugin:p", living),
        vec!["iframe"],
        "removing the last style keeps the frame for the next one"
    );
    alive.lock().clear();
    assert!(
        book.live("plugin:p", living).is_empty(),
        "closed frames drop out"
    );
    alive.lock().insert("iframe");
    book.note("plugin:p", "iframe", false, living);
    book.keep("plugin:p", false);
    assert!(
        book.live("plugin:p", living).is_empty(),
        "a stopped plugin forgets"
    );
}

const FRAME_RUN: &str = r#"
const vm = require("node:vm");
const fs = require("node:fs");
const sources = JSON.parse(fs.readFileSync(process.argv[1], "utf8"));
const posted = [];
const told = [];
const frames = { postMessage: (signal) => { posted.push(signal); return Promise.resolve(); } };
const frame = vm.createContext({
  URL,
  location: { href: "https://example.com/widget" },
  top: {},
  webkit: { messageHandlers: { ardiaPluginFrames: frames } },
  report: (value) => told.push(value),
});
for (const source of sources) vm.runInContext(source, frame);
console.log(JSON.stringify({ posted, told }));
"#;

#[test]
fn a_plugin_script_that_declares_global_this_runs_beside_the_bridge_registration() {
    let matches = vec!["https://example.com/*".to_owned()];
    let code = "const globalThis = 1;\nreport(typeof globalThis);";
    let spec = json!({ "matches": matches, "code": code, "allFrames": true });
    let mut set = ScriptSet::default();
    set.put_script(parse_script(&spec, Some(matches.as_slice()), "shadow".into()).unwrap())
        .unwrap();
    let register = style_shim::bridge_register_js();
    let sources: Vec<String> = set
        .webkit("plugin:p", Some("p"))
        .into_iter()
        .map(|script| script.source)
        .filter(|source| source.contains(&register) || source.contains("report("))
        .collect();
    assert_eq!(sources.len(), 2, "the registration is its own script");
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sources.json");
    std::fs::write(&file, serde_json::to_vec(&sources).unwrap()).unwrap();
    let ran: Value = serde_json::from_str(run_node(FRAME_RUN, &[&file]).trim()).unwrap();
    assert_eq!(
        ran,
        json!({ "posted": [style_shim::BRIDGE_SIGNAL], "told": ["number"] })
    );
}
