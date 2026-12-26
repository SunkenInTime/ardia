use std::path::Path;

use serde_json::{Map, Value, json};

use super::bridge_shim::{self, BridgeConfig};
use super::contributions::{
    Contributions, MAX_MATCHES, MAX_SCRIPTS, MAX_STYLES, RunAt, SCRIPTS_NAME, World, valid_item_id,
    valid_match,
};
use super::hot_reload::loaded::Loaded;
use super::{style_shim, url_match};

pub const MAX_SOURCE_BYTES: u64 = 1024 * 1024;
pub const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;
pub const SCRIPTS_VERSION: &str = "1.0.0";
pub use ardia_webkit::plugin_bridge::{Rule, WEBKIT_STYLE_MARK, WebKitScript};
pub const WEBKIT_STYLE_ID: &str = "data-ardia-plugin-style-id";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveScript {
    pub id: String,
    pub rule: Rule,
    pub run_at: RunAt,
    pub world: World,
    pub code: Vec<String>,
    pub runtime: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveStyle {
    pub id: String,
    pub rule: Rule,
    pub css: String,
    pub runtime: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptSet {
    pub scripts: Vec<LiveScript>,
    pub styles: Vec<LiveStyle>,
}

pub fn allowed(pattern: &str, declared: Option<&[String]>) -> bool {
    valid_match(pattern)
        && declared.is_some_and(|declared| {
            declared.is_empty() || declared.iter().any(|known| known == pattern)
        })
}

fn patterns(
    given: Option<&Value>,
    key: &str,
    required: bool,
    declared: Option<&[String]>,
) -> Result<Vec<String>, String> {
    let list: Option<Vec<String>> = match given {
        None | Some(Value::Null) if !required => Some(Vec::new()),
        Some(Value::Array(items))
            if items.len() <= MAX_MATCHES && (!required || !items.is_empty()) =>
        {
            items
                .iter()
                .map(|item| {
                    item.as_str()
                        .filter(|text| valid_match(text))
                        .map(str::to_owned)
                })
                .collect()
        }
        _ => None,
    };
    let list = list.ok_or_else(|| {
        format!("{key} must be a list of at most {MAX_MATCHES} http(s) match patterns like https://*.example.com/*")
    })?;
    if key == "matches"
        && let Some(outside) = list.iter().find(|pattern| !allowed(pattern, declared))
    {
        return Err(format!(
            "{outside} isn't one of the sites listed in capabilities.scripts"
        ));
    }
    Ok(list)
}

fn rule_of(spec: &Map<String, Value>, declared: Option<&[String]>) -> Result<Rule, String> {
    let all_frames = match spec.get("allFrames") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(on)) => *on,
        Some(_) => return Err("allFrames must be true or false".into()),
    };
    Ok(Rule {
        matches: patterns(spec.get("matches"), "matches", true, declared)?,
        exclude_matches: patterns(
            spec.get("excludeMatches"),
            "excludeMatches",
            false,
            declared,
        )?,
        all_frames,
    })
}

fn id_of(spec: &Map<String, Value>, fallback: String) -> Result<String, String> {
    match spec.get("id") {
        None | Some(Value::Null) => Ok(fallback),
        Some(Value::String(id)) if valid_item_id(id) => Ok(id.clone()),
        Some(_) => Err("id must be 1 to 64 letters, digits, dashes or underscores".into()),
    }
}

fn text_of(spec: &Map<String, Value>, key: &str) -> Result<String, String> {
    spec.get(key)
        .and_then(Value::as_str)
        .filter(|text| text.len() as u64 <= MAX_SOURCE_BYTES)
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "{key} must be text of at most {} KB",
                MAX_SOURCE_BYTES / 1024
            )
        })
}

pub fn parse_script(
    spec: &Value,
    declared: Option<&[String]>,
    fallback: String,
) -> Result<LiveScript, String> {
    let spec = spec.as_object().ok_or("the script must be an object")?;
    let run_at = match spec.get("runAt") {
        None | Some(Value::Null) => RunAt::DocumentIdle,
        Some(value) => value
            .as_str()
            .and_then(RunAt::parse)
            .ok_or("runAt must be document_start, document_end or document_idle")?,
    };
    let world = match spec.get("world") {
        None | Some(Value::Null) => World::Isolated,
        Some(value) => value
            .as_str()
            .and_then(World::parse)
            .ok_or("world must be ISOLATED or MAIN")?,
    };
    Ok(LiveScript {
        id: id_of(spec, fallback)?,
        rule: rule_of(spec, declared)?,
        run_at,
        world,
        code: vec![text_of(spec, "code")?],
        runtime: true,
    })
}

pub fn parse_style(
    spec: &Value,
    declared: Option<&[String]>,
    fallback: String,
) -> Result<LiveStyle, String> {
    let spec = spec.as_object().ok_or("the style must be an object")?;
    Ok(LiveStyle {
        id: id_of(spec, fallback)?,
        rule: rule_of(spec, declared)?,
        css: text_of(spec, "css")?,
        runtime: true,
    })
}

pub fn read_source(dir: &Path, relative: &str) -> Result<String, String> {
    super::staging::read_plugin_file(dir, relative, MAX_SOURCE_BYTES)
}

impl ScriptSet {
    pub fn is_empty(&self) -> bool {
        self.scripts.is_empty() && self.styles.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.scripts
            .iter()
            .flat_map(|script| script.code.iter())
            .map(String::len)
            .chain(self.styles.iter().map(|style| style.css.len()))
            .sum()
    }

    pub fn from_contributions(
        dir: &Path,
        contributions: &Contributions,
        loaded: &Loaded,
    ) -> Result<ScriptSet, Vec<String>> {
        let mut problems = Vec::new();
        let mut read = |relative: &str| {
            loaded
                .page_asset(dir, relative)
                .map_err(|problem| problems.push(problem))
                .unwrap_or_default()
        };
        let scripts = contributions
            .scripts
            .iter()
            .map(|decl| LiveScript {
                id: decl.id.clone(),
                rule: Rule {
                    matches: decl.matches.clone(),
                    exclude_matches: decl.exclude_matches.clone(),
                    all_frames: decl.all_frames,
                },
                run_at: decl.run_at,
                world: decl.world,
                code: decl.js.iter().map(|path| read(path.as_str())).collect(),
                runtime: false,
            })
            .collect();
        let styles = contributions
            .styles
            .iter()
            .map(|decl| LiveStyle {
                id: decl.id.clone(),
                rule: Rule {
                    matches: decl.matches.clone(),
                    exclude_matches: decl.exclude_matches.clone(),
                    all_frames: decl.all_frames,
                },
                css: decl
                    .css
                    .iter()
                    .map(|path| read(path.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n"),
                runtime: false,
            })
            .collect();
        let set = ScriptSet { scripts, styles };
        if set.bytes() > MAX_TOTAL_BYTES {
            problems.push(format!(
                "scripts and styles hold at most {} MB",
                MAX_TOTAL_BYTES / 1024 / 1024
            ));
        }
        if problems.is_empty() {
            Ok(set)
        } else {
            Err(problems)
        }
    }

    fn fits(&self) -> Result<(), String> {
        if self.scripts.len() > MAX_SCRIPTS {
            return Err(format!("a plugin keeps at most {MAX_SCRIPTS} scripts"));
        }
        if self.styles.len() > MAX_STYLES {
            return Err(format!("a plugin keeps at most {MAX_STYLES} styles"));
        }
        if self.bytes() > MAX_TOTAL_BYTES {
            return Err(format!(
                "scripts and styles hold at most {} MB",
                MAX_TOTAL_BYTES / 1024 / 1024
            ));
        }
        Ok(())
    }

    pub fn put_script(&mut self, script: LiveScript) -> Result<(), String> {
        let mut next = self.clone();
        next.scripts.retain(|known| known.id != script.id);
        next.scripts.push(script);
        next.fits()?;
        *self = next;
        Ok(())
    }

    pub fn put_style(&mut self, style: LiveStyle) -> Result<(), String> {
        let mut next = self.clone();
        next.styles.retain(|known| known.id != style.id);
        next.styles.push(style);
        next.fits()?;
        *self = next;
        Ok(())
    }

    pub fn update_style(&mut self, id: &str, css: String) -> Result<(), String> {
        if css.len() as u64 > MAX_SOURCE_BYTES {
            return Err(format!(
                "css must be at most {} KB",
                MAX_SOURCE_BYTES / 1024
            ));
        }
        let mut next = self.clone();
        let style = next
            .styles
            .iter_mut()
            .find(|style| style.id == id)
            .ok_or_else(|| format!("there's no style {id}"))?;
        style.css = css;
        next.fits()?;
        *self = next;
        Ok(())
    }

    pub fn remove_script(&mut self, id: &str) -> bool {
        let before = self.scripts.len();
        self.scripts.retain(|script| script.id != id);
        before != self.scripts.len()
    }

    pub fn remove_style(&mut self, id: &str) -> bool {
        let before = self.styles.len();
        self.styles.retain(|style| style.id != id);
        before != self.styles.len()
    }

    pub fn list(&self) -> Value {
        let rule = |rule: &Rule| json!({ "matches": rule.matches, "excludeMatches": rule.exclude_matches, "allFrames": rule.all_frames });
        json!({
            "scripts": self.scripts.iter().map(|script| {
                let mut out = rule(&script.rule);
                out["id"] = json!(script.id);
                out["runAt"] = json!(script.run_at.as_str());
                out["world"] = json!(script.world.as_str());
                out["runtime"] = json!(script.runtime);
                out
            }).collect::<Vec<_>>(),
            "styles": self.styles.iter().map(|style| {
                let mut out = rule(&style.rule);
                out["id"] = json!(style.id);
                out["bytes"] = json!(style.css.len());
                out["runtime"] = json!(style.runtime);
                out
            }).collect::<Vec<_>>(),
        })
    }

    pub fn synthesize(
        &self,
        plugin_id: &str,
        name: &str,
        bridge: Option<&BridgeConfig>,
    ) -> Vec<(String, String)> {
        let mut files = Vec::new();
        let mut entries = Vec::new();
        let mut hosts: Vec<String> = Vec::new();
        for style in &self.styles {
            let file = style_shim::style_file(&style.id);
            files.push((file.clone(), style_shim::apply_js(style)));
            hosts.extend(style.rule.matches.iter().cloned());
            entries.push(json!({
                "matches": style.rule.matches,
                "exclude_matches": style.rule.exclude_matches,
                "js": [style_shim::STYLE_FILE, file],
                "run_at": "document_start",
                "all_frames": style.rule.all_frames,
            }));
        }
        for script in &self.scripts {
            let mut js = Vec::new();
            if bridge.is_some() && script.world == World::Isolated {
                js.push(bridge_shim::CONTENT_FILE.to_owned());
            }
            for (index, code) in script.code.iter().enumerate() {
                let file = format!("js/{}/{index}.js", script.id);
                files.push((file.clone(), code.clone()));
                js.push(file);
            }
            entries.push(json!({
                "matches": script.rule.matches,
                "exclude_matches": script.rule.exclude_matches,
                "js": js,
                "run_at": script.run_at.as_str(),
                "world": script.world.as_str(),
                "all_frames": script.rule.all_frames,
            }));
        }
        let mut manifest = json!({
            "manifest_version": 3,
            "name": format!("{name} page scripts"),
            "version": SCRIPTS_VERSION,
            "description": "Scripts and styles from an Ardia plugin.",
            "content_scripts": entries,
        });
        let mut workers = Vec::new();
        if let Some(config) = bridge {
            workers.push(bridge_shim::BACKGROUND_FILE);
            files.push((
                bridge_shim::BACKGROUND_FILE.to_owned(),
                bridge_shim::background_js(config),
            ));
            files.extend(bridge_shim::shim_files(&config.plugin_id, SCRIPTS_NAME));
        }
        if !self.styles.is_empty() {
            hosts.sort();
            hosts.dedup();
            manifest["permissions"] = json!(style_shim::STYLE_PERMISSIONS);
            manifest["host_permissions"] = json!(hosts);
            workers.push(style_shim::STYLE_WORKER_FILE);
            files.push((
                style_shim::STYLE_FILE.to_owned(),
                style_shim::content_js(&super::host::owner_of(plugin_id)),
            ));
            files.push((
                style_shim::STYLE_WORKER_FILE.to_owned(),
                style_shim::worker_js(&self.styles),
            ));
        }
        match workers.as_slice() {
            [] => {}
            [only] => manifest["background"] = json!({ "service_worker": only }),
            several => {
                let listed: Vec<String> = several
                    .iter()
                    .map(|file| json!(format!("/{file}")).to_string())
                    .collect();
                files.push((
                    bridge_shim::WORKER_FILE.to_owned(),
                    format!("importScripts({});\n", listed.join(", ")),
                ));
                manifest["background"] = json!({ "service_worker": bridge_shim::WORKER_FILE });
            }
        }
        let manifest = serde_json::to_string_pretty(&manifest).unwrap_or_default();
        files.push(("manifest.json".to_owned(), manifest));
        files
    }

    pub fn bridge_frame_rules(&self) -> Vec<Rule> {
        self.scripts
            .iter()
            .filter(|script| script.world == World::Isolated && script.rule.all_frames)
            .map(|script| script.rule.clone())
            .collect()
    }

    pub fn webkit(&self, owner: &str, bridge_plugin: Option<&str>) -> Vec<WebKitScript> {
        self.webkit_tracking(owner, bridge_plugin, false)
    }

    pub fn webkit_tracking(
        &self,
        owner: &str,
        bridge_plugin: Option<&str>,
        track_frames: bool,
    ) -> Vec<WebKitScript> {
        let mut out = Vec::new();
        let isolated = self
            .scripts
            .iter()
            .any(|script| script.world == World::Isolated);
        if let Some(plugin) = bridge_plugin.filter(|_| isolated) {
            out.push(super::webkit_bridge::shim_script(plugin));
        }
        let bridged_frames = bridge_plugin.is_some()
            && self
                .scripts
                .iter()
                .any(|script| script.world == World::Isolated && script.rule.all_frames);
        if track_frames || bridged_frames || !self.styles.is_empty() {
            out.push(WebKitScript {
                source: style_shim::frame_register_js(),
                at_start: true,
                main_world: false,
                all_frames: true,
                style: false,
            });
        }
        let owner = serde_json::to_string(owner).unwrap_or_default();
        for style in &self.styles {
            let css = serde_json::to_string(&style.css).unwrap_or_default();
            let id = serde_json::to_string(&style.id).unwrap_or_default();
            let body = format!(
                "const style = document.createElement(\"style\");\nstyle.setAttribute(\"{WEBKIT_STYLE_MARK}\", {owner});\nstyle.setAttribute(\"{WEBKIT_STYLE_ID}\", {id});\nstyle.textContent = {css};\n(document.head || document.documentElement).appendChild(style);"
            );
            out.push(WebKitScript {
                source: guarded(&style.rule, &body),
                at_start: true,
                main_world: false,
                all_frames: style.rule.all_frames,
                style: true,
            });
        }
        let register = style_shim::bridge_register_js();
        for script in &self.scripts {
            let at_start = script.run_at == RunAt::DocumentStart;
            let joins_bridge = bridge_plugin.is_some()
                && script.world == World::Isolated
                && script.rule.all_frames;
            if joins_bridge {
                out.push(WebKitScript {
                    source: guarded(&script.rule, &register),
                    at_start,
                    main_world: false,
                    all_frames: true,
                    style: false,
                });
            }
            out.push(WebKitScript {
                source: guarded(&script.rule, &script.code.join("\n;\n")),
                at_start,
                main_world: script.world == World::Main,
                all_frames: script.rule.all_frames,
                style: false,
            });
        }
        out
    }
}

pub fn guarded(rule: &Rule, body: &str) -> String {
    format!(
        "if ({}) {{\n{body}\n}}\n",
        url_match::test_js(&rule.matches, &rule.exclude_matches),
    )
}
