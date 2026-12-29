use serde_json::{Map, Value};

use super::bridge_shim::{BACKGROUND_FILE, CONTENT_FILE, SHIM_DIR, WORKER_BESIDE, WORKER_FILE};

pub const MAX_DECODE_ROUNDS: usize = 8;

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_once(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let pair = (bytes[at] == b'%')
            .then(|| Some((hex(*bytes.get(at + 1)?)?, hex(*bytes.get(at + 2)?)?)))
            .flatten();
        match pair {
            Some((high, low)) => {
                out.push(high * 16 + low);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn normalize_resource(raw: &str) -> String {
    let mut text = raw.to_owned();
    for _ in 0..MAX_DECODE_ROUNDS {
        let next = decode_once(&text);
        if next == text {
            break;
        }
        text = next;
    }
    let mut text = text.trim().replace('\\', "/").to_ascii_lowercase();
    while text.contains("//") {
        text = text.replace("//", "/");
    }
    while text.contains("/./") {
        text = text.replace("/./", "/");
    }
    loop {
        if let Some(rest) = text.strip_prefix("./") {
            text = rest.to_owned();
        } else if let Some(rest) = text.strip_prefix('/') {
            text = rest.to_owned();
        } else {
            return text;
        }
    }
}

fn collapse_stars(pattern: &str) -> Vec<char> {
    let pattern = pattern.replace("**/", "*");
    let mut out: Vec<char> = Vec::with_capacity(pattern.len());
    for c in pattern.chars() {
        if c == '*' && out.last() == Some(&'*') {
            continue;
        }
        out.push(c);
    }
    out
}

pub fn glob_matches(pattern: &str, path: &str) -> bool {
    let pattern = collapse_stars(pattern);
    let path: Vec<char> = path.chars().collect();
    let (mut p, mut s) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while s < path.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, s));
                p += 1;
            }
            Some(c) if *c == '?' || *c == path[s] => {
                p += 1;
                s += 1;
            }
            _ => match star {
                Some((at, from)) => {
                    p = at + 1;
                    s = from + 1;
                    star = Some((at, from + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

fn reaches_shim(raw: &str) -> bool {
    let probes = [BACKGROUND_FILE, WORKER_FILE, CONTENT_FILE];
    let resource = normalize_resource(raw);
    resource.contains(SHIM_DIR) || probes.iter().any(|probe| glob_matches(&resource, probe))
}

fn hits_shim(path: &str) -> bool {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.first().copied() == Some(SHIM_DIR) || parts.last().copied() == Some(WORKER_BESIDE)
}

fn in_shim_dir(raw: &str) -> bool {
    let decoded = normalize_resource(raw);
    let stripped = decoded.split(['?', '#']).next().unwrap_or("");
    hits_shim(&decoded) || hits_shim(stripped)
}

pub fn exposes_shim(manifest: &Map<String, Value>) -> bool {
    let exposed_war = manifest
        .get("web_accessible_resources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|entry| {
            entry
                .get("resources")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|resource| resource.as_str().map(str::to_owned))
        .any(|resource| reaches_shim(&resource));
    let exposed_scripts = manifest
        .get("content_scripts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|entry| {
            ["js", "css"]
                .into_iter()
                .filter_map(move |key| entry.get(key))
        })
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_str)
        .any(in_shim_dir);
    let exposed_worker = manifest
        .get("background")
        .and_then(Value::as_object)
        .and_then(|bg| bg.get("service_worker"))
        .and_then(Value::as_str)
        .is_some_and(in_shim_dir);
    exposed_war || exposed_scripts || exposed_worker
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn exposes(resource: &str) -> bool {
        let manifest = json!({ "web_accessible_resources": [{ "resources": [resource], "matches": ["<all_urls>"] }] });
        exposes_shim(manifest.as_object().unwrap())
    }

    #[test]
    fn every_spelling_that_reaches_the_shim_folder_is_refused() {
        for resource in [
            "ardia_bridge/**",
            "ardia_bridge/**/*.js",
            "%61rdia_bridge/background.js",
            "%61rdia_bridge/*",
            "%2561rdia_bridge/background.js",
            "./ardia_bridge/background.js",
            "/ARDIA_BRIDGE/worker.js",
            "//ardia_bridge//content.js",
            "**/background.js",
            "????????????/background.js",
            "*",
            "*/*.js",
            "a?dia_bridge/content.js",
        ] {
            assert!(exposes(resource), "{resource} must be refused");
        }
        for resource in ["images/*.png", "public/page.html", "**/*.css", "*.svg"] {
            assert!(!exposes(resource), "{resource} stays allowed");
        }
    }

    #[test]
    fn globs_follow_chromium_semantics() {
        assert!(glob_matches("*", "ardia_bridge/background.js"));
        assert!(glob_matches(
            "ardia_bridge/**/*.js",
            "ardia_bridge/background.js"
        ));
        assert!(glob_matches(
            "**/background.js",
            "ardia_bridge/background.js"
        ));
        assert!(glob_matches("a?c", "abc"));
        assert!(!glob_matches("a?c", "ac"));
        assert!(!glob_matches("*.css", "ardia_bridge/background.js"));
        assert_eq!(normalize_resource("%2e/%41RDIA_BRIDGE"), "ardia_bridge");
        assert_eq!(
            normalize_resource(&"%25".repeat(3)),
            normalize_resource(&"%25".repeat(3))
        );
    }

    #[test]
    fn a_classic_worker_in_a_subfolder_still_finds_its_relative_helpers() {
        let mut manifest = json!({
            "manifest_version": 3,
            "background": { "service_worker": "bg/worker.js" },
        })
        .as_object()
        .unwrap()
        .clone();
        let files =
            super::super::bridge_shim::patch_manifest(&mut manifest, "p", "companion").unwrap();
        let entry = manifest["background"]["service_worker"].as_str().unwrap();
        assert_eq!(entry, "bg/ardia_bridge_worker.js");
        let wrapper = &files.iter().find(|(path, _)| path == entry).unwrap().1;
        assert!(wrapper.starts_with("importScripts("));
        assert!(wrapper.contains("\"/bg/worker.js\""));
        let base = url::Url::parse("chrome-extension://abcdefghijklmnopabcdefghijklmnop/").unwrap();
        let worker_url = base.join(entry).unwrap();
        assert_eq!(
            worker_url.join("./helper.js").unwrap().path(),
            "/bg/helper.js"
        );

        let mut module = json!({
            "manifest_version": 3,
            "background": { "service_worker": "./sw.js", "type": "module" },
        })
        .as_object()
        .unwrap()
        .clone();
        let files =
            super::super::bridge_shim::patch_manifest(&mut module, "p", "companion").unwrap();
        assert_eq!(
            module["background"]["service_worker"],
            "ardia_bridge_worker.js"
        );
        assert!(files[0].1.contains("import \"/sw.js\";"));
    }

    #[test]
    fn content_scripts_and_service_worker_cannot_reference_the_shim_folder() {
        for world in [None, Some("MAIN")] {
            for script in [
                "ardia_bridge/background.js",
                "./ardia_bridge/background.js",
                "/ARDIA_BRIDGE/background.js",
                "%61rdia_bridge/background.js",
                "foo/../ardia_bridge/background.js",
                "ardia_bridge/background.js#v1",
                "ardia_bridge/content.js",
                "bg/ardia_bridge_worker.js",
                "ardia_bridge_worker.js#v1",
                "bg/ardia_bridge_worker.js?q=1",
                "ardia_bridge_worker.js%23x",
                "foo#bar/ardia_bridge_worker.js",
                "foo?bar/ardia_bridge_worker.js",
                "foo%23bar/ardia_bridge_worker.js",
            ] {
                let mut entry = json!({ "matches": ["<all_urls>"], "js": [script] });
                if let Some(world) = world {
                    entry["world"] = json!(world);
                }
                let mut manifest = json!({
                    "manifest_version": 3,
                    "content_scripts": [entry],
                })
                .as_object()
                .unwrap()
                .clone();
                assert!(exposes_shim(&manifest), "{script} ({world:?})");
                assert!(
                    super::super::bridge_shim::patch_manifest(&mut manifest, "p", "companion")
                        .is_err()
                );
            }
        }
        for worker in [
            "ardia_bridge/background.js",
            "ardia_bridge_worker.js#v1",
            "bg/ardia_bridge_worker.js?q=1",
        ] {
            let mut worker_ref = json!({
                "manifest_version": 3,
                "background": { "service_worker": worker },
            })
            .as_object()
            .unwrap()
            .clone();
            assert!(exposes_shim(&worker_ref), "{worker}");
            assert!(
                super::super::bridge_shim::patch_manifest(&mut worker_ref, "p", "companion")
                    .is_err(),
                "{worker}"
            );
        }
        let mut query_worker = json!({
            "manifest_version": 3,
            "background": { "service_worker": "bg/worker.js#v1" },
        })
        .as_object()
        .unwrap()
        .clone();
        assert!(
            super::super::bridge_shim::patch_manifest(&mut query_worker, "p", "companion").is_err()
        );
        let benign = json!({
            "manifest_version": 3,
            "background": { "service_worker": "scripts/ardia_bridge_helpers.js" },
            "content_scripts": [{
                "matches": ["<all_urls>"],
                "js": ["content.js", "scripts/ardia_bridge_helpers.js", "ardia_bridge_helpers.js", "dir#1/content.js"],
                "css": ["styles/ardia_bridge_theme.css"],
                "world": "MAIN"
            }],
        });
        assert!(!exposes_shim(benign.as_object().unwrap()));
    }
}
