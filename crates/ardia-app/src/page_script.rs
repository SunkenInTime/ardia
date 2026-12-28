use std::time::Duration;

use ardia_engine::EngineTabId;
use ardia_state::TabId;
use futures::FutureExt as _;
use futures::channel::oneshot;
use futures::future::LocalBoxFuture;
use serde_json::Value;

use crate::coordinator::AppCoordinator;
use crate::webkit::page;
use crate::webkit::site_data::with_deadline;

pub const EVALUATE_DEADLINE: Duration = Duration::from_millis(400);

const STRING_PAYLOADS: [&str; 5] = ["\"", "'", "`", "JSON.stringify(", "String("];

fn identifier(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$'
}

fn past_quoted(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            byte if byte == quote => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

fn past_space(bytes: &[u8], mut at: usize) -> usize {
    loop {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let rest = &bytes[at.min(bytes.len())..];
        if rest.starts_with(b"//") {
            while at < bytes.len() && bytes[at] != b'\n' {
                at += 1;
            }
        } else if rest.starts_with(b"/*") {
            at = rest
                .windows(2)
                .skip(2)
                .position(|pair| pair == b"*/")
                .map_or(bytes.len(), |end| at + end + 4);
        } else {
            return at;
        }
    }
}

fn result_payload(body: &str, after_name: usize) -> Option<&str> {
    let bytes = body.as_bytes();
    let open = past_space(bytes, after_name);
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let name = past_space(bytes, open + 1);
    if !matches!(bytes.get(name)?, b'"' | b'\'' | b'`') {
        return None;
    }
    let end = past_quoted(bytes, name);
    if body.get(name + 1..end.checked_sub(1)?)? != "result" {
        return None;
    }
    let next = past_space(bytes, end);
    match bytes.get(next) {
        Some(b',') => Some(&body[past_space(bytes, next + 1)..]),
        Some(b')') => Some(""),
        _ => None,
    }
}

const REGEX_AFTER_WORDS: [&str; 13] = [
    "return",
    "typeof",
    "case",
    "do",
    "else",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "instanceof",
    "yield",
];

fn past_regex(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    let mut in_class = false;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'\n' => return start + 1,
            b'[' => {
                in_class = true;
                at += 1;
            }
            b']' => {
                in_class = false;
                at += 1;
            }
            b'/' if !in_class => {
                at += 1;
                while at < bytes.len() && identifier(bytes[at]) {
                    at += 1;
                }
                return at;
            }
            _ => at += 1,
        }
    }
    bytes.len()
}

fn past_template<'a>(body: &'a str, start: usize, found: &mut Vec<&'a str>) -> usize {
    let bytes = body.as_bytes();
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'`' => return at + 1,
            b'$' if bytes.get(at + 1) == Some(&b'{') => at = scan_code(body, at + 2, true, found),
            _ => at += 1,
        }
    }
    bytes.len()
}

fn scan_code<'a>(
    body: &'a str,
    mut at: usize,
    in_template: bool,
    found: &mut Vec<&'a str>,
) -> usize {
    let bytes = body.as_bytes();
    let mut depth = 0usize;
    let mut regex_allowed = true;
    while at < bytes.len() {
        let byte = bytes[at];
        let next = bytes.get(at + 1).copied();
        match byte {
            b'"' | b'\'' => {
                at = past_quoted(bytes, at);
                regex_allowed = false;
            }
            b'`' => {
                at = past_template(body, at, found);
                regex_allowed = false;
            }
            b'/' if matches!(next, Some(b'/' | b'*')) => at = past_space(bytes, at),
            b'/' if regex_allowed => {
                at = past_regex(bytes, at);
                regex_allowed = false;
            }
            b'{' => {
                depth += 1;
                at += 1;
                regex_allowed = true;
            }
            b'}' => {
                if in_template && depth == 0 {
                    return at + 1;
                }
                depth = depth.saturating_sub(1);
                at += 1;
                regex_allowed = true;
            }
            b')' | b']' => {
                at += 1;
                regex_allowed = false;
            }
            b'+' | b'-' if next == Some(byte) => at += 2,
            byte if identifier(byte) => {
                let start = at;
                while at < bytes.len() && identifier(bytes[at]) {
                    at += 1;
                }
                let word = &body[start..at];
                if word == "post"
                    && let Some(payload) = result_payload(body, at)
                {
                    found.push(payload);
                }
                regex_allowed = REGEX_AFTER_WORDS.contains(&word);
            }
            byte if byte.is_ascii_whitespace() => at += 1,
            _ => {
                at += 1;
                regex_allowed = true;
            }
        }
    }
    at
}

fn result_payloads(body: &str) -> Vec<&str> {
    let mut found = Vec::new();
    scan_code(body, 0, false, &mut found);
    found
}

pub fn posts_its_result(body: &str) -> bool {
    !result_payloads(body).is_empty()
}

pub fn posts_only_strings(body: &str) -> bool {
    result_payloads(body).iter().all(|payload| {
        STRING_PAYLOADS
            .iter()
            .any(|start| payload.starts_with(start))
    })
}

fn refused(body: &str) -> Option<LocalBoxFuture<'static, Option<Value>>> {
    if posts_its_result(body) && posts_only_strings(body) {
        return None;
    }
    log::error!("a page script was refused because it never posts its result as text");
    ardia_telemetry::counts::count("page_scripts_refused_without_post");
    Some(futures::future::ready(None).boxed_local())
}

impl AppCoordinator {
    pub(crate) fn has_loaded_page(&self, tab: &TabId) -> bool {
        page::has(tab) || self.engine_tab(tab).is_some()
    }

    pub(crate) fn evaluate_page(
        &self,
        tab: &TabId,
        body: &str,
    ) -> LocalBoxFuture<'static, Option<Value>> {
        self.evaluate_page_within(tab, body, EVALUATE_DEADLINE)
    }

    pub(crate) fn evaluate_page_within(
        &self,
        tab: &TabId,
        body: &str,
        deadline: Duration,
    ) -> LocalBoxFuture<'static, Option<Value>> {
        if let Some(refused) = refused(body) {
            return refused;
        }
        if page::has(tab) {
            let (answer, reply) = oneshot::channel();
            page::evaluate(
                tab,
                body,
                Box::new(move |result| {
                    let value = result.and_then(|text| serde_json::from_str::<Value>(&text).ok());
                    let _ = answer.send(value);
                }),
            );
            return with_deadline(reply.map(|r| r.ok().flatten()), deadline, None).boxed_local();
        }
        let Some(engine_tab) = self.engine_tab(tab) else {
            return futures::future::ready(None).boxed_local();
        };
        self.evaluate_engine_tab(engine_tab, body, Some(deadline))
    }

    pub(crate) fn evaluate_engine_tab(
        &self,
        engine_tab: EngineTabId,
        body: &str,
        deadline: Option<Duration>,
    ) -> LocalBoxFuture<'static, Option<Value>> {
        if let Some(refused) = refused(body) {
            return refused;
        }
        let Some(engine) = self.engine() else {
            return futures::future::ready(None).boxed_local();
        };
        let reply = engine
            .evaluate_js(engine_tab, body)
            .map(|reply| reply.ok().flatten());
        match deadline {
            Some(deadline) => with_deadline(reply, deadline, None).boxed_local(),
            None => reply.boxed_local(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    const RAW_EVALUATORS: [&str; 2] = [".evaluate_js(", "page::evaluate("];

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    fn outside_the_shared_evaluator(root: &Path) -> Vec<String> {
        let mut files = Vec::new();
        sources(root, &mut files);
        let mut found = Vec::new();
        for file in files {
            let relative = file.strip_prefix(root).unwrap_or(&file);
            if relative == Path::new("page_script.rs") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            for (at, line) in text.lines().enumerate() {
                if RAW_EVALUATORS.iter().any(|raw| line.contains(raw)) {
                    found.push(format!("{}:{}", relative.display(), at + 1));
                }
            }
        }
        found
    }

    #[test]
    fn only_a_bookmarklet_the_person_starts_reaches_a_webkit_pages_own_world() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        let naming = |name: &str| {
            let mut found: Vec<String> = files
                .iter()
                .filter(|file| !file.ends_with("page_script.rs"))
                .filter(|file| std::fs::read_to_string(file).is_ok_and(|text| names(&text, name)))
                .map(|file| {
                    let name = file.strip_prefix(&root).unwrap_or(file);
                    name.to_string_lossy().replace('\\', "/")
                })
                .collect();
            found.sort();
            found
        };
        assert_eq!(naming("run_bookmarklet"), ["bookmark_actions.rs"]);
        assert_eq!(
            naming("run_bookmarklet_in"),
            [
                "bookmark_actions.rs",
                "coordinator/host_commands.rs",
                "scripting.rs"
            ],
            "where it is written, a bookmark the person opens, and AppleScript behind its own setting"
        );
    }

    fn names(text: &str, name: &str) -> bool {
        text.split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|word| word == name)
    }

    #[test]
    fn any_spelling_of_a_call_names_the_bookmarklet_runner() {
        for call in [
            "app.run_bookmarklet_in(&tab, url)",
            "AppCoordinator::run_bookmarklet_in(&app, &tab, url)",
            "app\n    .run_bookmarklet_in (&tab, url)",
            "let run = AppCoordinator::run_bookmarklet_in;",
        ] {
            assert!(names(call, "run_bookmarklet_in"), "{call}");
            assert!(!names(call, "run_bookmarklet"), "{call}");
        }
        assert!(names(
            "use page::{run_bookmarklet as run};",
            "run_bookmarklet"
        ));
    }

    #[test]
    fn a_script_must_post_its_result_to_be_sent() {
        assert!(super::posts_its_result(r#"post("result", "1")"#));
        assert!(super::posts_its_result("post('result', JSON.stringify(1))"));
        assert!(!super::posts_its_result("[innerWidth, innerHeight]"));
        assert!(!super::posts_its_result("post(\"other\", \"1\")"));
    }

    #[test]
    fn a_script_must_post_text_because_both_bridges_drop_anything_else() {
        assert!(super::posts_only_strings(r#"post("result", "true")"#));
        assert!(super::posts_only_strings(
            "post('result', JSON.stringify({ a: 1 }))"
        ));
        assert!(super::posts_only_strings(r#"post("result", String(1))"#));
        assert!(!super::posts_only_strings(
            r#"post("result", window.opener ? true : false)"#
        ));
        assert!(!super::posts_only_strings(
            r#"if (a) post("result", "1"); else post("result", 2)"#
        ));
        assert!(super::refused(r#"post("result", !!window.opener)"#).is_some());
        assert!(super::refused(r#"post("result", "1")"#).is_none());
    }

    #[test]
    fn the_guard_reads_real_calls_and_not_text_that_only_looks_like_one() {
        assert!(!super::posts_only_strings(r#"post ( "result" , true )"#));
        assert!(!super::posts_only_strings("post(\n  'result'\n  , 1)"));
        assert!(!super::posts_only_strings(r#"post("result")"#));
        assert!(super::posts_only_strings(r#"post( "result" ,"ok")"#));
        let quoted = r#"const note = "post('result', true)"; post("result", note ? "1" : "0")"#;
        assert_eq!(super::result_payloads(quoted).len(), 1);
        assert!(!super::posts_only_strings(quoted));
        assert!(!super::posts_its_result(
            r#"// post("result", "1")
const x = 1;"#
        ));
        assert!(!super::posts_its_result(r#"repost("result", "1")"#));
        let regex =
            r#"const odd = (v) => /[{}"\\]/.test(v) || /[.#[]/.test(v); post("result", "1")"#;
        assert_eq!(super::result_payloads(regex), vec![r#""1")"#]);
        let template = r#"const t = `a ${post("result", 2)} "b`; post("result", "3")"#;
        assert_eq!(super::result_payloads(template).len(), 2);
        assert!(!super::posts_only_strings(template));
        assert!(super::posts_its_result(
            "x = a / b; post(\"result\", \"1\") / 2"
        ));
        for postfix in [
            r#"n++ / 2; const q = "/"; post("result", "1")"#,
            r#"m-- / 2; const q = "/"; post("result", "1")"#,
        ] {
            assert_eq!(
                super::result_payloads(postfix),
                vec![r#""1")"#],
                "{postfix}"
            );
        }
        let prefix = r#"x = ++n; const r = /"/; post("result", "1")"#;
        assert_eq!(super::result_payloads(prefix), vec![r#""1")"#]);
        let user = crate::scripting::execute_body("post('result', true); 42");
        assert!(
            super::posts_its_result(&user) && super::posts_only_strings(&user),
            "a user script is data inside the wrapper, so only the wrapper's own calls count"
        );
    }

    #[test]
    fn every_shipped_page_script_posts_its_result() {
        let unsaved = format!(
            "post(\"result\", JSON.stringify({}))",
            crate::webkit::tabs::UNSAVED_WORK
        );
        let built = [
            crate::webkit::swap::first_paint_script(Some((0, 1)), true),
            crate::webkit::swap::first_paint_script(None, false),
            crate::scripting::execute_body("1 + 1"),
            unsaved,
        ];
        for script in [
            crate::site::SELECTION_FOR_FIND_SCRIPT,
            crate::coordinator::PAGE_DRAW_STATE_SCRIPT,
            crate::webkit::swap::SCROLL_POSITION,
            crate::webkit::tabs::HAS_OPENER,
        ]
        .into_iter()
        .chain(built.iter().map(String::as_str))
        {
            assert!(super::posts_its_result(script), "{script}");
            assert!(super::posts_only_strings(script), "{script}");
        }
    }

    fn assets(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                assets(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "js") {
                out.push(path);
            }
        }
    }

    #[test]
    fn every_shipped_asset_script_leaves_the_guard_in_step() {
        let mut files = Vec::new();
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        assets(&manifest_dir.join("assets"), &mut files);
        assets(&manifest_dir.join("../ardia-webkit/assets"), &mut files);
        assert!(files.len() >= 10, "{files:?}");
        for file in files {
            let text = std::fs::read_to_string(&file).expect("the asset reads");
            let body = format!("{text}\nn++ / 2; const slash = \"/\";\npost(\"result\", \"tail\")");
            let payloads = super::result_payloads(&body);
            assert!(
                payloads.last().is_some_and(|p| p.starts_with("\"tail\"")),
                "{} leaves the scanner inside a string, regex or comment",
                file.display()
            );
        }
        let keys = crate::content_blocker::scripts::PickerKeys::new().expect("picker keys");
        let picker = crate::content_blocker::scripts::picker_call(
            &keys,
            crate::content_blocker::scripts::PickerOp::Unhide,
            &[],
        );
        assert_eq!(
            super::result_payloads(&picker).len(),
            3,
            "every one of the picker wrapper's answers is seen past the picker's regexes"
        );
        assert!(super::refused(&picker).is_none(), "the element picker runs");
    }

    #[test]
    fn page_script_runs_only_through_the_shared_bounded_evaluator() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let found = outside_the_shared_evaluator(&root);
        assert!(
            found.is_empty(),
            "page script that waits for post(\"result\") must go through AppCoordinator::evaluate_page, evaluate_page_within or evaluate_engine_tab: {found:?}"
        );
    }
}
