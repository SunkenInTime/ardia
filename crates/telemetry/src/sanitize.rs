use std::sync::OnceLock;

use regex::{Captures, Regex};
use serde_json::{Map, Value};

const FILE_EXTENSIONS: &str = "json|jsonl|js|mjs|cjs|jsx|ts|tsx|map|bundle|jsbundle|hbc|html?|css|txt|md|rtf|csv|log|ips|plist|xml|ya?ml|pdf|docx?|xlsx?|pptx?|key|pages|numbers|png|jpe?g|gif|webp|heic|svg|ico|icns|mp[34]|m4[av]|mov|avi|mkv|webm|wav|aac|flac|zip|gz|tgz|tar|7z|rar|dmg|pkg|app|crx|xpi|db|sqlite|sqlite3|ldb|sst";

struct Rules {
    tokens: Vec<(Regex, &'static str)>,
    bearer: Regex,
    secret: Regex,
    text: Vec<(Regex, &'static str)>,
    long_token: Regex,
}

fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|_| Regex::new("$^").expect("empty pattern"))
}

struct Classes {
    word: &'static str,
    digit: &'static str,
}

const ASCII_CLASSES: Classes = Classes {
    word: "A-Za-z0-9_",
    digit: "0-9",
};

const UNICODE_CLASSES: Classes = Classes {
    word: r"\w",
    digit: r"\d",
};

fn build_rules(classes: &Classes) -> Rules {
    let w = classes.word;
    let d = classes.digit;
    Rules {
        tokens: vec![
            (
                compile(
                    r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)",
                ),
                "<token>",
            ),
            (
                compile(&format!(
                    r"\b(?:gh[pousr]_[A-Za-z0-9]{{20,}}|github_pat_[{w}]{{20,}}|glpat-[{w}-]{{20,}})"
                )),
                "<token>",
            ),
            (
                compile(&format!(
                    r"\bsk-(?:ant-|proj-|svcacct-|admin-)?[{w}-]{{16,}}"
                )),
                "<token>",
            ),
            (
                compile(r"\b(?:[rsp]k_(?:live|test)_[A-Za-z0-9]{16,}|whsec_[A-Za-z0-9]{16,})"),
                "<token>",
            ),
            (
                compile(r"\bxox[abposre]-[A-Za-z0-9-]{10,}|\bxapp-[A-Za-z0-9-]{10,}"),
                "<token>",
            ),
            (
                compile(&format!(
                    r"\bAIza[{w}-]{{30,}}|\bya29\.[{w}-]{{20,}}|\b1//0[{w}-]{{20,}}"
                )),
                "<token>",
            ),
            (compile(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"), "<token>"),
            (
                compile(&format!(r"\beyJ[{w}-]{{6,}}\.[{w}-]{{6,}}(?:\.[{w}-]*)?")),
                "<token>",
            ),
        ],
        bearer: compile(&format!(
            r"(?i)\b(?:Bearer|Basic|Token)\s+([{w}.~+/=-]{{8,}})"
        )),
        secret: compile(
            r"(?i)\b((?:pass(?:word|wd|phrase)?|pwd|secret|client[_-]?secret|api[_-]?key|access[_-]?token|refresh[_-]?token|auth[_-]?token|token)\s*[=:]\s*)([^\s,;&<>]+)",
        ),
        text: vec![
            (
                compile(
                    r"(?i)\b(?:about|data|blob|javascript|mailto|file|chrome|ardia|chrome-extension|devtools|view-source):\S+",
                ),
                "<url>",
            ),
            (
                compile(r#"(?i)\b[a-z][a-z0-9+.-]*://[^\s"'<>)\]}]*"#),
                "<url>",
            ),
            (
                compile(&format!(r"[{w}.%+-]+@[{w}-]+(?:\.[{w}-]+)+")),
                "<email>",
            ),
            (
                compile(r#"(^|[\s(\[{=:,"'])~?/?(?:[^\s/"'<>()\[\]{}]+/)+[^\s"'<>()\[\]{},;]*"#),
                "${1}<path>",
            ),
            (compile(r"(^|[\s(\[{=:,])~($|[\s)\]},;])"), "${1}<path>${2}"),
            (
                compile(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b"),
                "<id>",
            ),
            (
                compile(&format!(
                    r"\b(?:[{d}]{{1,3}}\.){{3}}[{d}]{{1,3}}(?::[{d}]+)?\b"
                )),
                "<ip>",
            ),
            (compile(r"(?i)\[[0-9a-f:]*:[0-9a-f:]*\]"), "<ip>"),
            (
                compile(&format!(
                    r"(?i)(^|[^{w}.<])[{w}-]+(?:[{w}.-]*)\.(?:{FILE_EXTENSIONS})\b"
                )),
                "${1}<file>",
            ),
            (
                compile(&format!(
                    r"(?i)\b(?:[a-z0-9-]+\.)+(?:[a-z]{{2,24}}|xn--[a-z0-9-]+)\b(?::[{d}]+)?"
                )),
                "<host>",
            ),
            (
                compile(&format!(r"(?i)\b(?:localhost|127\.0\.0\.1)(?::[{d}]+)?\b")),
                "<host>",
            ),
            (compile(&format!(r"\b[{d}]{{5,}}\b")), "<n>"),
            (compile(r"(?i)\b(?:0x)?[0-9a-f]{12,}\b"), "<hex>"),
        ],
        long_token: compile(r"[A-Za-z0-9+/_-]{32,}={0,2}"),
    }
}

fn ascii_rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| build_rules(&ASCII_CLASSES))
}

fn unicode_rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| build_rules(&UNICODE_CLASSES))
}

fn rules_for(text: &str) -> &'static Rules {
    if text.is_ascii() {
        ascii_rules()
    } else {
        unicode_rules()
    }
}

fn is_webui_segment(segment: &str) -> bool {
    (1..=32).contains(&segment.len())
        && segment
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_webui_page(value: &str) -> bool {
    match value.split_once('/') {
        Some((a, b)) => !b.contains('/') && is_webui_segment(a) && is_webui_segment(b),
        None => is_webui_segment(value),
    }
}

fn is_webui_pages(value: &str) -> bool {
    let mut count = 0usize;
    for item in value.split(',') {
        count += 1;
        if count > 3 {
            return false;
        }
        let Some((page, digits)) = item.split_once(':') else {
            return false;
        };
        if !is_webui_page(page)
            || !(1..=6).contains(&digits.len())
            || !digits.bytes().all(|b| b.is_ascii_digit())
        {
            return false;
        }
    }
    count > 0
}

fn is_webui_page_key(key: &str) -> bool {
    key == "webui_page" || key.ends_with("_webui_page")
}

fn is_webui_pages_key(key: &str) -> bool {
    key == "webui_pages" || key.ends_with("_webui_pages")
}

fn is_source_place_key(key: &str) -> bool {
    matches!(key, "crash_fatal_at" | "crash_posted_from")
}

fn has_digit_or_sign(text: &str, signs: &str) -> bool {
    text.chars()
        .any(|c| c.is_ascii_digit() || signs.contains(c))
}

pub fn scrub_tokens(text: &str) -> String {
    scrub_tokens_with(rules_for(text), text)
}

fn scrub_tokens_with(rules: &Rules, text: &str) -> String {
    let mut text = text.to_owned();
    for (index, (pattern, placeholder)) in rules.tokens.iter().enumerate() {
        text = pattern.replace_all(&text, *placeholder).into_owned();
        if index == 0 {
            text = rules
                .bearer
                .replace_all(&text, |caps: &Captures| {
                    if has_digit_or_sign(&caps[1], "+/=") {
                        "<token>".to_owned()
                    } else {
                        caps[0].to_owned()
                    }
                })
                .into_owned();
        }
    }
    rules
        .secret
        .replace_all(&text, |caps: &Captures| {
            let value = &caps[2];
            let length = value.chars().count();
            let marked = length >= 6 && has_digit_or_sign(value, "!#$%*+./=?@^_~-");
            if marked || length >= 16 {
                format!("{}<secret>", &caps[1])
            } else {
                caps[0].to_owned()
            }
        })
        .into_owned()
}

const QUOTES: [char; 6] = ['"', '\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}', '`'];

fn until_first_quote(line: &str) -> Option<String> {
    let mut previous: Option<char> = None;
    for (index, character) in line.char_indices() {
        let apostrophe_quote =
            character == '\'' && !previous.is_some_and(|p| p.is_ascii_alphanumeric());
        if QUOTES.contains(&character) || apostrophe_quote {
            return Some(format!("{}<text>", &line[..index]));
        }
        previous = Some(character);
    }
    None
}

fn without_partial_last_word(text: &str) -> String {
    text.char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or_else(String::new, |(index, _)| text[..index].to_owned())
}

fn looks_random(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_digit())
        && text.chars().any(|c| c.is_ascii_uppercase())
        && text.chars().any(|c| c.is_ascii_lowercase())
}

fn take_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

fn redact_with(rules: &Rules, text: &str) -> String {
    let mut text = scrub_tokens_with(rules, text);
    for (pattern, placeholder) in &rules.text {
        text = pattern.replace_all(&text, *placeholder).into_owned();
    }
    rules
        .long_token
        .replace_all(&text, |caps: &Captures| {
            if looks_random(&caps[0]) {
                "<token>".to_owned()
            } else {
                caps[0].to_owned()
            }
        })
        .into_owned()
}

pub fn scrub_text(input: &str, max: usize) -> String {
    let first_line = input.split('\n').next().unwrap_or("");
    let first_line = first_line.strip_suffix('\r').unwrap_or(first_line);
    let capped = first_line.chars().count() > max;
    let mut text = if capped {
        take_chars(first_line, max.saturating_sub(1))
    } else {
        first_line.to_owned()
    };
    let before_quote = until_first_quote(&text);
    let ends_at_quote = before_quote.is_some();
    text = match before_quote {
        Some(cut) => cut,
        None if capped => without_partial_last_word(&text),
        None => text,
    };
    text = redact_with(rules_for(&text), &text);
    text = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    if text.chars().count() >= max {
        return format!("{}…", take_chars(&text, max.saturating_sub(1)));
    }
    if capped && !ends_at_quote {
        format!("{text}…")
    } else {
        text
    }
}

pub fn is_source_place(text: &str) -> bool {
    if text.len() > 80 {
        return false;
    }
    let Some((file, line)) = text.rsplit_once(':') else {
        return false;
    };
    if !(1..=6).contains(&line.len())
        || !line.as_bytes()[0].is_ascii_digit()
        || line.as_bytes()[0] == b'0'
        || !line.bytes().all(|b| b.is_ascii_digit())
    {
        return false;
    }
    let Some((stem, ext)) = file.rsplit_once('.') else {
        return false;
    };
    if !(1..=70).contains(&stem.len())
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
    {
        return false;
    }
    matches!(
        ext,
        "cc" | "cpp"
            | "cxx"
            | "c"
            | "h"
            | "hh"
            | "hpp"
            | "mm"
            | "m"
            | "swift"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "mjs"
    )
}

pub fn valid_key(key: &str) -> bool {
    let rest = key.strip_prefix('$').unwrap_or(key);
    let bytes = rest.as_bytes();
    (1..=49).contains(&bytes.len())
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

fn scrub_string(key: &str, value: &str) -> String {
    if is_webui_page_key(key) && is_webui_page(value) {
        return value.to_owned();
    }
    if is_webui_pages_key(key) && is_webui_pages(value) {
        return value.to_owned();
    }
    scrub_text(value, 64)
}

pub fn clean_properties(props: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in props {
        if !valid_key(key) {
            continue;
        }
        match value {
            Value::Null | Value::Bool(_) => {
                out.insert(key.clone(), value.clone());
            }
            Value::Number(number) => {
                if number.as_f64().is_some_and(f64::is_finite) {
                    out.insert(key.clone(), value.clone());
                }
            }
            Value::String(text) if is_source_place_key(key) => {
                let kept = is_source_place(text).then(|| Value::String(text.clone()));
                out.insert(key.clone(), kept.unwrap_or(Value::Null));
            }
            Value::String(text) => {
                out.insert(key.clone(), Value::String(scrub_string(key, text)));
            }
            Value::Array(_) | Value::Object(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_loses_urls_paths_ids_and_quoted_titles() {
        let scrubbed = scrub_text(
            r#"Telemetry test error reading /Users/someone/Library/secret.json for "Private Title" at https://private.example/page?q=1"#,
            200,
        );
        assert_eq!(scrubbed, "Telemetry test error reading <path> for <text>");
        assert_eq!(
            scrub_text("failed at https://a.example/x and b@c.io", 200),
            "failed at <url> and <email>"
        );
        assert_eq!(
            scrub_text("id 0bfd5903-d13d-44db-aa99-127354f336d5 10.0.0.1", 200),
            "id <id> <ip>"
        );
        assert_eq!(scrub_text("open config.json now", 200), "open <file> now");
        assert_eq!(
            scrub_text("host api.example.com:443 code 123456", 200),
            "host <host> code <n>"
        );
        assert_eq!(scrub_text("password=hunter2!", 200), "password=<secret>");
        assert_eq!(scrub_text("Bearer abcdefgh1234", 200), "<token>");
        assert_eq!(scrub_text("line one\nline two", 200), "line one");
        assert_eq!(scrub_text("aaaa bbbb cccc", 8), "aaaa…");
        assert_eq!(scrub_text("it's fine", 200), "it's fine");
    }

    #[test]
    fn text_outside_ascii_keeps_its_redaction() {
        assert_eq!(
            scrub_text("failed for josé.núñez@exämple.de today", 200),
            "failed for <email> today"
        );
        assert_eq!(scrub_text("用户@例子.公司 bounced", 200), "<email> bounced");
        assert_eq!(
            scrub_text("password:\u{00a0}hunter2!x", 200),
            "password: <secret>"
        );
        assert_eq!(
            scrub_text("api_key\u{2003}=\u{00a0}sk3tch-Pa55word", 200),
            "api_key = <secret>"
        );
        assert_eq!(scrub_text("Bearer\u{00a0}abcdefgh1234", 200), "<token>");
        assert_eq!(scrub_text("open résumé.pdf now", 200), "open <file> now");
        assert_eq!(scrub_text("opened Übersicht.docx", 200), "opened <file>");
        assert_eq!(
            scrub_text("read\u{00a0}/Users/jörg/Library/notes failed", 200),
            "read <path> failed"
        );
        assert_eq!(scrub_text("code ١٢٣٤٥٦ é", 200), "code <n> é");
        assert_eq!(scrub_text("ip ١٠.٠.٠.١ é", 200), "ip <ip> é");
    }

    #[test]
    fn ascii_rules_match_unicode_rules_on_ascii_text() {
        let corpus = [
            "failed at https://a.example/x and b@c.io",
            "password\x0B=\x0Chunter2!x and token:\x0Babcdefgh12",
            "Bearer\x0Cabcdefgh1234 Basic\x0Bzz",
            "open\x0Bconfig.json\x0C/Users/me/a/b now ~ (~)",
            "id 0bfd5903-d13d-44db-aa99-127354f336d5 10.0.0.1:80 [::1]",
            "ghp_abcdefghijklmnopqrstuvwxyz sk-proj-abcdefghijklmnopq AKIAABCDEFGHIJKLMNOP",
            "eyJhbGciOi.eyJzdWIiOi.sig AIzaSyA-abcdefghijklmnopqrstuvwxyz1234 ya29.abcdefghijklmnopqrstu",
            "host api.example.com:443 localhost:3000 code 123456 0xdeadbeefcafe",
            "aB3dE5fG7hI9jK1lM3nO5pQ7rS9tU1vW3xY5 plain_words_only_here_and_there_too",
            "mailto:x@y.z view-source:abc data:text/plain,hello file:///etc/hosts",
            "a_b-c.d_e@f-g.h_i x.y.z.w.tar.gz _x.json -y.md",
            "client-secret: abcdef1 refresh_token = 0123456789abcdef0",
        ];
        for text in corpus {
            assert_eq!(
                redact_with(ascii_rules(), text),
                redact_with(unicode_rules(), text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn properties_keep_only_named_scalars() {
        let props = json!({
            "ok": 1, "$session_id": "s", "flag": true, "none": null,
            "Bad Key": 1, "nested": {"a": 1}, "list": [1],
            "nan_free": 1.5, "title": "see https://x.example/y",
            "ctx_webui_page": "settings/general", "ctx_webui_pages": "history:3,settings:1",
            "prev_webui_page": "https://evil.example",
        });
        let cleaned = clean_properties(props.as_object().expect("map"));
        assert_eq!(
            Value::Object(cleaned),
            json!({
                "ok": 1, "$session_id": "s", "flag": true, "none": null, "nan_free": 1.5,
                "title": "see <url>", "ctx_webui_page": "settings/general",
                "ctx_webui_pages": "history:3,settings:1", "prev_webui_page": "<url>",
            })
        );
        assert!(!valid_key(&"k".repeat(60)));
    }

    #[test]
    fn a_crashs_source_places_keep_their_file_name_and_anything_else_is_dropped() {
        let cleaned = |fatal: &str, posted: &str| {
            Value::Object(clean_properties(
                json!({"crash_fatal_at": fatal, "crash_posted_from": posted})
                    .as_object()
                    .expect("map"),
            ))
        };
        assert_eq!(
            cleaned("logging.cc:843", "login_handler.cc:430"),
            json!({"crash_fatal_at": "logging.cc:843", "crash_posted_from": "login_handler.cc:430"})
        );
        assert_eq!(
            cleaned("https://example.com/a.cc:1", "/Users/someone/a.cc:2"),
            json!({"crash_fatal_at": null, "crash_posted_from": null})
        );
        for host in [
            "127.0.0.1:443",
            "example.com:443",
            "10.0.0.2:8080",
            "localhost:3000",
            "internal.example.rs:8443",
            "a.cc:0",
        ] {
            assert_eq!(
                cleaned(host, host),
                json!({"crash_fatal_at": null, "crash_posted_from": null}),
                "{host}"
            );
        }
        let long = format!("{:x<57}.cc:123", "soft_navigation_heuristics_");
        assert_eq!(long.len(), 64);
        for place in [
            "task_annotator.cc:91",
            "RCTScrollView.m:1536",
            "ac_seams.mm:12",
            "CrashReports.swift:310",
            "lib.rs:4",
            long.as_str(),
        ] {
            assert_eq!(cleaned(place, place)["crash_posted_from"], place);
        }
    }
}
