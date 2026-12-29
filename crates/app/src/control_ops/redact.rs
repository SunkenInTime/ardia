use std::sync::LazyLock;

use regex::{Captures, Regex};

pub const REDACTED: &str = "[redacted]";
pub const MAX_MESSAGE_LENGTH: usize = 1000;

const SECRET_NAMES: &str = "pass(?:word|wd|phrase)?|pwd|secret|token|access[_-]?token|refresh[_-]?token|id[_-]?token|auth[_-]?token|api[_-]?key|apikey|access[_-]?key|auth(?:orization)?|session(?:[_-]?id)?|sid|cookie|set-cookie|credentials?|client[_-]?secret|private[_-]?key|otp|code[_-]?verifier|signature|sig";

fn rx(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|_| Regex::new("$^").expect("an empty pattern compiles"))
}

static NAMED_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    rx(&format!(
        r#"(?i)((?:["'])?\b(?:{SECRET_NAMES})\b(?:["'])?\s*[:=]\s*)(?:"((?:[^"\\]|\\[\s\S]?)*)(?:"|$)|'((?:[^'\\]|\\[\s\S]?)*)(?:'|$)|((?:[^\s"',;&}}\[\]]|\[[^\s"',;&}}\[\]]*\]|\[)+))"#
    ))
});
static AUTH_SCHEMES: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)^(?:Bearer|Basic|Token|Digest)$"));
static ALREADY_REDACTED_QUOTED: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)^(?:\[redacted\]|(?:Bearer|Basic|Token|Digest)\s+\[redacted\])$"));
static COOKIE_PAIR_REDACTED: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)^[^=;,\s]+=\[redacted\]$"));
static SCHEME_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)\b(Bearer|Basic|Token|Digest)\s+([A-Za-z0-9._~+/=-]+)"));
static AUTH_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    rx(
        r#"(?i)\b((?:Proxy-)?Authorization["']?\s*[:=]\s*)(?:"((?:[^"\\]|\\[\s\S]?)*)(?:"|$)|'((?:[^'\\]|\\[\s\S]?)*)(?:'|$)|([^\r\n]*))"#,
    )
});
static COOKIE_HEADER: LazyLock<Regex> =
    LazyLock::new(|| rx(r"(?i)\b(Set-Cookie|Cookie)(\s*:\s*)([^\r\n]*)"));
static COOKIE_PAIR: LazyLock<Regex> = LazyLock::new(|| rx(r#"([^=;,\s]+)\s*=\s*("[^"]*"|[^;]*)"#));
static JWT: LazyLock<Regex> =
    LazyLock::new(|| rx(r"\beyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]*"));
static JWT_PART: LazyLock<Regex> =
    LazyLock::new(|| rx(r"\beyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\."));
static PRIVATE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    rx(r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)")
});
static OPAQUE: LazyLock<Regex> = LazyLock::new(|| rx(r"[A-Za-z0-9_+/=-]{24,}"));
static USER_INFO: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)^([a-z][a-z0-9+.-]*://)[^/?#\s]*@"));
static ORIGIN: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)^([a-z][a-z0-9+.-]*://)([^/]*)"));
static HEX: LazyLock<Regex> = LazyLock::new(|| rx(r"(?i)^[0-9a-f]+$"));
static SLUG: LazyLock<Regex> = LazyLock::new(|| rx(r"^[a-z]+(?:[-_][a-z0-9]+)+$"));
static CREDENTIAL_SCHEME: LazyLock<Regex> =
    LazyLock::new(|| rx(r"^\s*([A-Za-z][A-Za-z0-9_-]*)\s+\S"));

const BASE64_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn decoded_base64(text: &str) -> Option<String> {
    let body = text.trim_end_matches('=');
    if body.is_empty()
        || body
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || c == '+' || c == '/'))
        || body.len() % 4 == 1
    {
        return None;
    }
    let mut bits = 0u32;
    let mut value = 0u32;
    let mut out = String::new();
    for digit in body.chars() {
        let index = BASE64_DIGITS.find(digit).unwrap_or(0) as u32;
        value = (value << 6) | index;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(char::from(((value >> bits) & 0xff) as u8));
        }
    }
    Some(out)
}

fn scheme_credential(scheme: &str, value: &str) -> bool {
    match scheme.to_ascii_lowercase().as_str() {
        "bearer" => true,
        "basic" => {
            (value.len() >= 3 && decoded_base64(value).is_some_and(|d| d.contains(':')))
                || (value.len() >= 8
                    && value
                        .chars()
                        .any(|c| c.is_ascii_digit() || matches!(c, '+' | '/' | '=')))
        }
        _ => {
            value.len() >= 6
                && value.chars().any(|c| {
                    c.is_ascii_digit() || matches!(c, '.' | '_' | '~' | '+' | '/' | '=' | '-')
                })
        }
    }
}

fn hidden_credential(value: &str) -> String {
    match CREDENTIAL_SCHEME.captures(value).and_then(|c| c.get(1)) {
        Some(scheme) => format!("{} {REDACTED}", scheme.as_str()),
        None => REDACTED.to_owned(),
    }
}

fn js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn stops_url(c: char) -> bool {
    matches!(c, '"' | '\'' | '<' | '>' | '`') || js_space(c)
}

fn scheme_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')
}

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn trailing_prose(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?')
}

fn user_info_end(text: &[char], from: usize) -> usize {
    let (mut round, mut square) = (0usize, 0usize);
    let mut at = None;
    for (i, &c) in text.iter().enumerate().skip(from) {
        if stops_url(c) || matches!(c, '/' | '?' | '#') {
            break;
        }
        match c {
            '(' => round += 1,
            ')' if round == 0 => break,
            ')' => round -= 1,
            '[' => square += 1,
            ']' if square == 0 => break,
            ']' => square -= 1,
            '@' if round == 0 && square == 0 => at = Some(i),
            _ => {}
        }
    }
    at.map_or(from, |at| at + 1)
}

fn url_end(text: &[char], from: usize) -> usize {
    let (mut round, mut square) = (0usize, 0usize);
    let mut i = user_info_end(text, from);
    while i < text.len() {
        let c = text[i];
        if stops_url(c) {
            break;
        }
        match c {
            '(' => round += 1,
            ')' if round == 0 => break,
            ')' => round -= 1,
            '[' => square += 1,
            ']' if square == 0 => break,
            ']' => square -= 1,
            _ => {}
        }
        i += 1;
    }
    while i > from && trailing_prose(text[i - 1]) {
        i -= 1;
    }
    i
}

fn scheme_start(text: &[char], sep: usize, floor: usize) -> Option<usize> {
    let mut i = sep;
    while i > floor && scheme_char(text[i - 1]) {
        i -= 1;
    }
    while i < sep && !text[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == sep || (i > 0 && word_char(text[i - 1])) {
        return None;
    }
    Some(i)
}

fn find_from(text: &[char], needle: &[char], from: usize) -> Option<usize> {
    (from..text.len().saturating_sub(needle.len() - 1)).find(|&i| text[i..].starts_with(needle))
}

fn redact_urls_in(text: &str, clipped: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let sep_chars: Vec<char> = "://".chars().collect();
    let mut out = String::new();
    let (mut last, mut cursor, mut floor) = (0usize, 0usize, 0usize);
    while cursor < chars.len() {
        let Some(sep) = find_from(&chars, &sep_chars, cursor) else {
            break;
        };
        let start = scheme_start(&chars, sep, floor);
        let after = sep + 3;
        floor = after;
        cursor = after;
        let Some(start) = start.filter(|s| *s >= last) else {
            continue;
        };
        let end = url_end(&chars, after);
        if end <= after {
            continue;
        }
        out.extend(&chars[last..start]);
        let found: String = chars[start..end].iter().collect();
        out.push_str(&redact_url(&found, clipped && end == chars.len()));
        last = end;
        cursor = end;
        floor = end;
    }
    out.extend(&chars[last.min(chars.len())..]);
    out
}

fn looks_secret(piece: &str) -> bool {
    let units = piece.encode_utf16().count();
    if units >= 32 && HEX.is_match(piece) {
        return true;
    }
    if units < 24 {
        return false;
    }
    let lower = piece.chars().any(|c| c.is_ascii_lowercase());
    let upper = piece.chars().any(|c| c.is_ascii_uppercase());
    let digit = piece.chars().any(|c| c.is_ascii_digit());
    let classes = [lower, upper, digit].iter().filter(|b| **b).count();
    digit && classes >= 2 && !SLUG.is_match(piece)
}

fn decode_uri_component(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn secret_segment(segment: &str) -> bool {
    let decoded = decode_uri_component(segment).unwrap_or_else(|| segment.to_owned());
    JWT_PART.is_match(&decoded)
        || decoded.split(['-', '_', '.', '~']).any(looks_secret)
        || looks_secret(&decoded)
}

fn valid_port(port: &str) -> bool {
    (1..=5).contains(&port.len())
        && port.chars().all(|c| c.is_ascii_digit())
        && port.parse::<u32>().is_ok_and(|p| p <= 65535)
}

pub fn redact_url(url: &str, clipped: bool) -> String {
    if url.is_empty() {
        return String::new();
    }
    let minimized = crate::control_decide::minimized_url(url);
    let bare = USER_INFO.replace(minimized, "$1").into_owned();
    let origin_match = ORIGIN.captures(&bare);
    let origin = origin_match
        .as_ref()
        .and_then(|c| c.get(0))
        .map_or("", |m| m.as_str())
        .to_owned();
    let path = &bare[origin.len()..];
    if let Some(found) = &origin_match {
        let scheme = found.get(1).map_or("", |m| m.as_str());
        let authority = found.get(2).map_or("", |m| m.as_str());
        if !authority.starts_with('[')
            && let Some(colon) = authority.find(':')
        {
            let after = &authority[colon + 1..];
            if !valid_port(after) || (clipped && path.is_empty()) {
                return format!("{scheme}{REDACTED}");
            }
        }
    }
    let shown: Vec<&str> = path
        .split('/')
        .map(|segment| {
            if !segment.is_empty() && secret_segment(segment) {
                REDACTED
            } else {
                segment
            }
        })
        .collect();
    format!("{origin}{}", shown.join("/"))
}

fn group<'a>(caps: &'a Captures, index: usize) -> Option<&'a str> {
    caps.get(index).map(|m| m.as_str())
}

pub fn redact_text(text: &str, clipped: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    let mut out = PRIVATE_KEY.replace_all(text, REDACTED).into_owned();
    out = redact_urls_in(&out, clipped);
    out = AUTH_HEADER
        .replace_all(&out, |caps: &Captures| {
            let lead = group(caps, 1).unwrap_or_default();
            if let Some(double) = group(caps, 2) {
                return format!("{lead}\"{}\"", hidden_credential(double));
            }
            if let Some(single) = group(caps, 3) {
                return format!("{lead}'{}'", hidden_credential(single));
            }
            match group(caps, 4) {
                Some(bare) if !bare.trim().is_empty() => {
                    format!("{lead}{}", hidden_credential(bare))
                }
                _ => group(caps, 0).unwrap_or_default().to_owned(),
            }
        })
        .into_owned();
    out = COOKIE_HEADER
        .replace_all(&out, |caps: &Captures| {
            let value = group(caps, 3).unwrap_or_default();
            let pairs = COOKIE_PAIR.replace_all(value, |pair: &Captures| {
                format!("{}={REDACTED}", group(pair, 1).unwrap_or_default())
            });
            format!(
                "{}{}{}",
                group(caps, 1).unwrap_or_default(),
                group(caps, 2).unwrap_or_default(),
                pairs
            )
        })
        .into_owned();
    out = SCHEME_TOKEN
        .replace_all(&out, |caps: &Captures| {
            let scheme = group(caps, 1).unwrap_or_default();
            let value = group(caps, 2).unwrap_or_default();
            if scheme_credential(scheme, value) {
                format!("{scheme} {REDACTED}")
            } else {
                group(caps, 0).unwrap_or_default().to_owned()
            }
        })
        .into_owned();
    out = JWT.replace_all(&out, REDACTED).into_owned();
    out = NAMED_SECRET
        .replace_all(&out, |caps: &Captures| {
            let found = group(caps, 0).unwrap_or_default();
            let lead = group(caps, 1).unwrap_or_default();
            let double = group(caps, 2);
            let quoted = double.or(group(caps, 3));
            if let Some(quoted) = quoted {
                if ALREADY_REDACTED_QUOTED.is_match(quoted.trim()) {
                    return found.to_owned();
                }
                return if double.is_some() {
                    format!("{lead}\"{REDACTED}\"")
                } else {
                    format!("{lead}'{REDACTED}'")
                };
            }
            match group(caps, 4) {
                None => found.to_owned(),
                Some(bare)
                    if AUTH_SCHEMES.is_match(bare)
                        || bare == REDACTED
                        || (lead.to_ascii_lowercase().contains("cookie")
                            && COOKIE_PAIR_REDACTED.is_match(bare)) =>
                {
                    found.to_owned()
                }
                Some(_) => format!("{lead}{REDACTED}"),
            }
        })
        .into_owned();
    out = OPAQUE
        .replace_all(&out, |caps: &Captures| {
            let found = group(caps, 0).unwrap_or_default();
            let stripped: String = found
                .chars()
                .filter(|c| !matches!(c, '+' | '/' | '='))
                .collect();
            if found.contains(REDACTED) || !looks_secret(&stripped) {
                found.to_owned()
            } else {
                REDACTED.to_owned()
            }
        })
        .into_owned();
    if out.encode_utf16().count() > MAX_MESSAGE_LENGTH {
        let mut kept = String::new();
        let mut units = 0;
        for c in out.chars() {
            units += c.len_utf16();
            if units > MAX_MESSAGE_LENGTH - 1 {
                break;
            }
            kept.push(c);
        }
        kept.push('…');
        return kept;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_matches_the_old_apps_tab_diagnostics_output() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("fixtures/redaction.json")).expect("fixture parses");
        assert!(cases.len() > 40);
        let mut wrong = Vec::new();
        for case in &cases {
            let input = case["input"].as_str().unwrap_or_default();
            let clipped = case["clipped"].as_bool().unwrap_or(false);
            if redact_text(input, clipped) != case["text"].as_str().unwrap_or_default() {
                wrong.push(format!(
                    "text {input:?} {clipped}: {:?}",
                    redact_text(input, clipped)
                ));
            }
            if redact_url(input, clipped) != case["url"].as_str().unwrap_or_default() {
                wrong.push(format!(
                    "url {input:?} {clipped}: {:?}",
                    redact_url(input, clipped)
                ));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn hostile_inputs_never_panic_the_redactor() {
        for value in crate::control_ops::tests::shared_hostile_raw() {
            let _ = redact_text(&value, true);
            let _ = redact_url(&value, true);
        }
        for text in ["%", "%zz", "a://", "://", "x://@", "[[[[", "\u{0}", "é://é"] {
            let _ = redact_text(text, false);
            let _ = redact_url(text, true);
        }
    }
}
