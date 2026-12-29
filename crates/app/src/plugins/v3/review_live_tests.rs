use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Map, Value, json};
use ui::plugins::disclosure::AccessToggle;

use super::bridge_shim;
use super::contributions::{MAX_MATCH_STARS, valid_match};
use super::fake_engine::{FakeEngine, PLUGIN, WAIT, config, fake_id, manager, owned, plugin};
use super::scripts::{Rule, ScriptSet, guarded, parse_style};
use super::staging::{self, Journal};
use super::style_shim;
use super::themes::{PluginThemes, Themes};
use super::webkit_bridge::{Fence, style_sync_js, subframe_styles};

#[test]
fn a_profile_that_loads_later_gets_active_plugins_and_pending_cleanup() {
    let data = tempfile::tempdir().unwrap();
    let config_dir = tempfile::tempdir().unwrap();
    plugin(data.path(), json!({}));
    let engine = FakeEngine::with_profiles(&["Default"]);
    let gone = fake_id("gone");
    let gone_path = staging::staged_dir(data.path(), "gone", "companion").unwrap();
    engine.installed.lock().insert(
        "Later".into(),
        vec![(gone.clone(), gone_path.display().to_string())],
    );
    Journal::load(data.path())
        .record(owned("gone", "companion", "Later", &gone))
        .unwrap();
    let manager = manager(data.path(), config_dir.path(), &engine, true);
    manager.discover();
    assert_eq!(
        manager.set_grant(PLUGIN, AccessToggle::Enabled, true),
        Ok(true)
    );
    manager.start();
    assert!(manager.settle_extensions(WAIT));
    assert_eq!(engine.ids("Default").len(), 1);
    assert_eq!(
        engine.ids("Later"),
        vec![gone.clone()],
        "Later isn't loaded"
    );

    engine.profiles.lock().push("Later".into());
    manager.profiles_changed();
    assert!(manager.settle_extensions(WAIT));
    let later = engine.ids("Later");
    assert_eq!(later.len(), 1, "the running plugin installs into Later");
    assert_ne!(later[0], gone, "and the orphan is cleaned out of it");
    let journal = Journal::load(data.path());
    assert!(journal.of("gone").is_empty());
    assert_eq!(journal.of(PLUGIN).len(), 2);
    assert_eq!(manager.shutdown(), 1);
}

#[test]
fn a_late_webkit_update_from_a_retired_instance_is_ignored() {
    let mut fence = Fence::default();
    assert!(fence.admit("plugin:p", 1, false));
    assert!(
        fence.admit("plugin:p", 1, false),
        "the same instance updates"
    );
    assert!(fence.admit("plugin:p", 1, true), "it clears on teardown");
    assert!(
        !fence.admit("plugin:p", 1, false),
        "a set queued before the clear can't come back"
    );
    assert!(fence.admit("plugin:p", 2, false), "a new instance starts");
    assert!(!fence.admit("plugin:p", 1, false), "the old one stays out");
    assert!(!fence.admit("plugin:p", 1, true), "even its late clear");
    assert!(fence.admit("plugin:q", 1, false), "owners are fenced apart");
    assert!(super::pillars::next_generation() < super::pillars::next_generation());
}

fn kitchen_themes() -> PluginThemes {
    let manifest =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/kitchen-sink/plugin.json");
    let parsed = super::manifest::parse(&std::fs::read_to_string(manifest).unwrap())
        .expect("the kitchen sink manifest parses");
    PluginThemes::from_contributions(&parsed.contributions.themes)
}

#[test]
fn the_kitchen_sink_github_rule_applies_only_in_dark_mode() {
    let themes_of = kitchen_themes();
    assert_eq!(themes_of.bases.len(), 1);
    let sink = themes_of.bases[0].1.clone();
    let github = themes_of.sites[0].2.clone();
    let themes = Themes::new(Arc::new(|_| {}));
    themes.replace("kitchen-sink", None, themes_of);
    themes.set_host(Some("github.com".into()));
    themes.set_dark(true);
    let mut dark = theme::plugin_overlay::Overlay::default();
    dark.layer(&sink.for_mode(true));
    dark.layer(&github.for_mode(true));
    assert_eq!(
        themes.applied(),
        Some(dark),
        "dark mode gets the GitHub palette"
    );
    assert!(
        themes
            .applied()
            .unwrap()
            .roles
            .dark
            .iter()
            .any(|(name, _)| name == "card")
    );
    themes.set_dark(false);
    let light = themes.applied().expect("the light base survives on GitHub");
    assert_eq!(light, sink.for_mode(false));
    assert!(light.roles.light.iter().any(|(name, _)| name == "accent"));
    assert!(!light.roles.light.iter().any(|(name, _)| name == "card"));
    assert_eq!(themes.describe("kitchen-sink")["active"], true);
}

#[test]
fn theme_descriptions_and_override_events_never_carry_the_visited_host() {
    let seen: Arc<parking_lot::Mutex<Vec<Value>>> = Arc::default();
    let themes = Themes::new(Arc::new(|_| {}));
    let sink = Arc::clone(&seen);
    themes.listen(
        "kitchen-sink",
        Some(Arc::new(move |payload: &Value| {
            sink.lock().push(payload.clone())
        })),
    );
    themes.replace("kitchen-sink", None, kitchen_themes());
    themes.set_dark(true);
    let visited = ["private.bank.example", "intranet.corp.example"];
    for host in visited {
        assert!(themes.set_host(Some("github.com".into())));
        assert!(themes.set_host(Some(host.into())));
    }
    let mut payloads = seen.lock().clone();
    assert!(
        payloads.len() >= 4,
        "the overrides event fired: {payloads:?}"
    );
    payloads.push(themes.describe("kitchen-sink"));
    themes.set_host(Some("github.com".into()));
    let active = themes.describe("kitchen-sink");
    assert_eq!(
        active["active"], true,
        "active still says a site theme applies"
    );
    payloads.push(active);
    for payload in &payloads {
        assert!(payload.get("host").is_none(), "{payload}");
        let text = payload.to_string();
        for host in visited {
            assert!(!text.contains(host), "{host} leaked into {text}");
        }
    }
}

#[test]
fn every_contributed_base_theme_layers_in_order() {
    let spec = |id: &str, tokens: Value| json!({ "id": id, "name": id, "tokens": tokens });
    let text = json!({
        "manifest": 3, "id": "bases", "name": "Bases", "version": "1.0.0",
        "capabilities": { "theme": true, "uiOverrides": true },
        "contributes": { "themes": [
            spec("one", json!({ "accent": "#ff0000", "surface": "#000000" })),
            spec("two", json!({ "accent": "#00ff00" })),
        ] },
    })
    .to_string();
    let parsed = super::manifest::parse(&text).expect("it parses");
    let both = PluginThemes::from_contributions(&parsed.contributions.themes);
    assert_eq!(both.bases.len(), 2, "no base is dropped");
    let themes = Themes::new(Arc::new(|_| {}));
    themes.replace("bases", None, both.clone());
    let mut expected = theme::plugin_overlay::Overlay::default();
    expected.layer(&both.bases[0].1.for_mode(true));
    expected.layer(&both.bases[1].1.for_mode(true));
    assert_eq!(themes.applied(), Some(expected));
}

fn manifest_problems(contributes: Value) -> Vec<String> {
    let text = json!({
        "manifest": 3, "id": "dupes", "name": "Dupes", "version": "1.0.0",
        "capabilities": { "scripts": ["https://example.com/*"] },
        "contributes": contributes,
    })
    .to_string();
    super::manifest::parse(&text).err().unwrap_or_default()
}

#[test]
fn duplicate_script_and_style_ids_are_refused() {
    let script = |id: Option<&str>| {
        let mut item = json!({ "matches": ["https://example.com/*"], "js": ["a.js"] });
        if let Some(id) = id {
            item["id"] = json!(id);
        }
        item
    };
    let style = |id: Option<&str>| {
        let mut item = json!({ "matches": ["https://example.com/*"], "css": ["a.css"] });
        if let Some(id) = id {
            item["id"] = json!(id);
        }
        item
    };
    for contributes in [
        json!({ "scripts": [script(Some("same")), script(Some("same"))] }),
        json!({ "scripts": [script(Some("script-1")), script(None)] }),
        json!({ "styles": [style(Some("same")), style(Some("same"))] }),
        json!({ "styles": [style(Some("style-1")), style(None)] }),
    ] {
        let problems = manifest_problems(contributes.clone());
        assert!(
            problems
                .iter()
                .any(|problem| problem.contains("more than one item with the id")),
            "{contributes}: {problems:?}"
        );
    }
    assert!(manifest_problems(json!({ "scripts": [script(None), script(None)] })).is_empty());
}

#[test]
fn star_heavy_patterns_are_refused_and_guards_never_backtrack() {
    let heavy = format!("https://example.com/{}", "*a".repeat(MAX_MATCH_STARS + 1));
    assert!(!valid_match(&heavy));
    assert!(valid_match(&format!(
        "https://example.com/{}",
        "*a".repeat(MAX_MATCH_STARS)
    )));
    let rule = Rule {
        matches: vec![
            "https://*.example.com/*".to_owned(),
            "https://*.example.com:8443/app/*/view".to_owned(),
        ],
        exclude_matches: vec!["https://*.example.com/private/*".to_owned()],
        all_frames: true,
    };
    let guard = guarded(&rule, "run();");
    assert!(!guard.contains("RegExp") && !guard.contains(".test("));
    assert!(guard.contains("indexOf") && guard.contains("\"8443\""));
    assert!(guard.contains("\"/private/\"") && guard.contains("run();"));
}

#[test]
fn two_bundled_extensions_never_share_a_content_core() {
    let manifest = r#"{"manifest_version":3,"content_scripts":[{"matches":["https://example.com/*"],"js":["c.js"]}]}"#;
    let mut files = BTreeMap::new();
    for scope in ["alpha", "beta"] {
        let mut parsed = serde_json::from_str::<Map<String, Value>>(manifest).unwrap();
        let shims: BTreeMap<String, String> = bridge_shim::patch_manifest(&mut parsed, "p", scope)
            .unwrap()
            .into_iter()
            .collect();
        files.insert(scope, shims);
    }
    let alpha = bridge_shim::mark("p", "alpha");
    let beta = bridge_shim::mark("p", "beta");
    assert_ne!(alpha, beta);
    let file = bridge_shim::CONTENT_FILE;
    assert!(files["alpha"][file].contains(&alpha) && !files["alpha"][file].contains(&beta));
    assert!(files["beta"][file].contains(&beta) && !files["beta"][file].contains(&alpha));
    let synthesized: BTreeMap<String, String> = ScriptSet::default()
        .synthesize("p", "Sink", Some(&config()))
        .into_iter()
        .collect();
    let scripts = bridge_shim::mark("p", super::contributions::SCRIPTS_NAME);
    assert!(synthesized[bridge_shim::CONTENT_FILE].contains(&scripts));
}

#[test]
fn receive_only_content_scripts_open_the_port() {
    let content = bridge_shim::content_js("p", "alpha");
    assert!(content.contains("on: subscribe"));
    assert!(content.contains("listening = true;\n    if (!port) open();"));
    assert!(content.contains("if (listening && alive())"));
    assert!(!content.contains("addEventListener(\"message\""));
}

fn styles() -> ScriptSet {
    let declared = vec!["https://example.com/*".to_owned()];
    let mut set = ScriptSet::default();
    for (id, frames) in [("top", false), ("everywhere", true)] {
        let spec = json!({ "matches": ["https://example.com/*"], "css": format!("/*{id}*/"), "allFrames": frames });
        set.put_style(parse_style(&spec, Some(declared.as_slice()), id.into()).unwrap())
            .unwrap();
    }
    set
}

#[test]
fn chromium_styles_follow_frames_and_leave_with_the_extension() {
    let set = styles();
    let files: BTreeMap<String, String> = set.synthesize("p", "Sink", None).into_iter().collect();
    let manifest: Value = serde_json::from_str(&files["manifest.json"]).unwrap();
    let entries = manifest["content_scripts"].as_array().unwrap();
    assert_eq!(entries[0]["all_frames"], false);
    assert_eq!(entries[1]["all_frames"], true);
    assert!(entries.iter().all(|entry| entry.get("css").is_none()));
    let core = &files[style_shim::STYLE_FILE];
    assert!(
        core.contains("data-ardia-plugin-style") && core.contains("data-ardia-plugin-style-id")
    );
    assert!(core.contains("\"plugin:p\""));
    assert!(core.contains("port.onDisconnect.addListener"));
    assert!(core.contains("else removeAll();"));
    assert!(core.contains("message.type === \"unstyle\""));
    let worker = &files[style_shim::STYLE_WORKER_FILE];
    assert!(worker.contains("\"allFrames\":false") && worker.contains("\"allFrames\":true"));
    assert!(worker.contains("chrome.scripting.executeScript"));
    assert!(worker.contains("chrome.runtime.onInstalled"));
    let top = &files["css/top.js"];
    assert!(top.contains("styles.put(\"top\", \"/*top*/\")"));
    assert!(top.contains("else styles.drop(\"top\")"));
}

#[test]
fn webkit_style_updates_reach_top_frames_and_all_frames_styles_reach_iframes() {
    let set = styles();
    let scripts = set.webkit("plugin:p", None);
    assert!(
        scripts.iter().any(|script| !script.style
            && script.all_frames
            && script.source.contains(style_shim::FRAME_HANDLER)),
        "every frame registers so live updates can find it"
    );
    let shown: Vec<_> = scripts
        .iter()
        .filter(|script| script.style)
        .cloned()
        .collect();
    let nested = subframe_styles(&shown);
    assert_eq!(nested.len(), 1);
    assert!(nested[0].source.contains("/*everywhere*/"));
    let top = style_sync_js("plugin:p", &shown);
    assert!(top.contains("/*top*/") && top.contains("/*everywhere*/"));
    let frame = style_sync_js("plugin:p", &nested);
    assert!(frame.contains("old.remove()") && !frame.contains("/*top*/"));
    let removed = style_sync_js("plugin:p", &[]);
    assert!(removed.contains("old.remove()") && !removed.contains("createElement"));
    assert!(
        ScriptSet::default().webkit("plugin:p", None).is_empty(),
        "no styles, no registration"
    );
}

#[test]
fn a_top_level_theme_choice_survives_startup() {
    let data = tempfile::tempdir().unwrap();
    let config_dir = tempfile::tempdir().unwrap();
    let engine = FakeEngine::with_profiles(&[]);
    let manager = manager(data.path(), config_dir.path(), &engine, false);
    for (id, call) in [
        ("applies", "apply({ tokens: { accent: \"#123456\" } });"),
        ("clears", "apply(null);"),
    ] {
        let dir = data.path().join("Plugins").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = json!({
            "manifest": 3, "id": id, "name": id, "version": "1.0.0", "main": "main.ts",
            "capabilities": { "theme": true, "uiOverrides": true },
            "contributes": { "themes": [{ "id": "base", "name": "Base", "tokens": { "accent": "#ff0000" } }] },
        });
        std::fs::write(dir.join("plugin.json"), manifest.to_string()).unwrap();
        std::fs::write(
            dir.join("main.ts"),
            format!("import {{ apply }} from \"ardia/theme\";\n{call}\n"),
        )
        .unwrap();
    }
    manager.discover();
    for id in ["applies", "clears"] {
        assert_eq!(manager.set_grant(id, AccessToggle::Enabled, true), Ok(true));
        manager
            .enable(id)
            .unwrap_or_else(|problem| panic!("{id}: {problem}"));
    }
    let themes = manager.themes();
    let applied = themes.of("applies");
    assert_eq!(applied.bases.len(), 1);
    assert_eq!(
        applied.bases[0].0, "runtime",
        "the plugin's own choice stays"
    );
    assert!(
        themes.of("clears").is_empty(),
        "a top-level clear stays cleared"
    );
    assert_eq!(manager.shutdown(), 2);
}
