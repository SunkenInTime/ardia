use serde_json::{Value, json};

pub const MAX_PATTERN_BYTES: usize = 512;
pub const MAX_MATCH_STARS: usize = 16;

fn valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && label
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn valid_site(site: &str) -> bool {
    let bare = site.strip_prefix("*.").unwrap_or(site);
    !bare.is_empty() && bare.len() <= 253 && bare.split('.').all(valid_label)
}

fn valid_host_pattern(host: &str) -> bool {
    if host == "*" {
        return true;
    }
    let host = match host.rsplit_once(':') {
        Some((name, port)) => {
            let port_ok = port == "*"
                || (!port.is_empty()
                    && port.len() <= 5
                    && port.chars().all(|c| c.is_ascii_digit()));
            if !port_ok {
                return false;
            }
            name
        }
        None => host,
    };
    valid_site(host)
}

pub fn valid_match(pattern: &str) -> bool {
    if pattern.is_empty()
        || pattern.len() > MAX_PATTERN_BYTES
        || pattern.matches('*').count() > MAX_MATCH_STARS
        || pattern.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '\\' | '"' | '\'' | '<' | '>' | '`')
        })
    {
        return false;
    }
    let Some((scheme, rest)) = pattern.split_once("://") else {
        return false;
    };
    if !matches!(scheme, "http" | "https" | "*") {
        return false;
    }
    let Some(slash) = rest.find('/') else {
        return false;
    };
    valid_host_pattern(&rest[..slash])
}

pub const MATCHER_JS: &str = r#"((rules, href) => {
  let url;
  try { url = new URL(href); } catch (error) { return false; }
  const scheme = url.protocol.slice(0, -1);
  const host = url.hostname.toLowerCase();
  const port = url.port || (scheme === "https" ? "443" : scheme === "http" ? "80" : "");
  const path = url.pathname + url.search;
  const glob = (parts, text) => {
    if (parts.length === 1) return text === parts[0];
    const last = parts[parts.length - 1];
    if (!text.startsWith(parts[0]) || !text.endsWith(last)) return false;
    const end = text.length - last.length;
    let at = parts[0].length;
    if (end < at) return false;
    for (let index = 1; index < parts.length - 1; index++) {
      const found = text.indexOf(parts[index], at);
      if (found < 0 || found + parts[index].length > end) return false;
      at = found + parts[index].length;
    }
    return true;
  };
  return rules.some((rule) => {
    if (rule.scheme === "*" ? scheme !== "http" && scheme !== "https" : scheme !== rule.scheme) return false;
    if (!rule.anyHost && host !== rule.host && !(rule.sub && host.endsWith("." + rule.host))) return false;
    if (rule.port !== null && port !== rule.port) return false;
    return glob(rule.path, path);
  });
})"#;

pub fn compile(pattern: &str) -> Option<Value> {
    if !valid_match(pattern) {
        return None;
    }
    let (scheme, rest) = pattern.split_once("://")?;
    let slash = rest.find('/')?;
    let (authority, path) = rest.split_at(slash);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, "*")) => (host, None),
        Some((host, port)) => (host, Some(port.to_owned())),
        None => (authority, None),
    };
    let host = host.to_ascii_lowercase();
    let (any_host, sub, host) = if host == "*" {
        (true, false, String::new())
    } else if let Some(domain) = host.strip_prefix("*.") {
        (false, true, domain.to_owned())
    } else {
        (false, false, host)
    };
    let parts: Vec<&str> = path.split('*').collect();
    Some(json!({
        "scheme": scheme,
        "anyHost": any_host,
        "sub": sub,
        "host": host,
        "port": port,
        "path": parts,
    }))
}

pub fn compiled(patterns: &[String]) -> Value {
    Value::Array(
        patterns
            .iter()
            .filter_map(|pattern| compile(pattern))
            .collect(),
    )
}

fn glob(parts: &[&str], text: &str) -> bool {
    let [first, middle @ .., last] = parts else {
        return parts.first().is_some_and(|only| text == *only);
    };
    if !text.starts_with(first) || !text.ends_with(last) {
        return false;
    }
    let end = text.len() - last.len();
    let mut at = first.len();
    if end < at {
        return false;
    }
    for part in middle {
        match text[at..].find(part) {
            Some(found) if at + found + part.len() <= end => at += found + part.len(),
            _ => return false,
        }
    }
    true
}

fn one(pattern: &str, url: &url::Url) -> bool {
    if !valid_match(pattern) {
        return false;
    }
    let Some((scheme, rest)) = pattern.split_once("://") else {
        return false;
    };
    let Some(slash) = rest.find('/') else {
        return false;
    };
    let (authority, path) = rest.split_at(slash);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, "*")) => (host, None),
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let found = url.scheme();
    let scheme_ok = match scheme {
        "*" => found == "http" || found == "https",
        _ => found == scheme,
    };
    let seen = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let host = host.to_ascii_lowercase();
    let host_ok = match host.strip_prefix("*.") {
        _ if host == "*" => true,
        Some(domain) => seen == domain || seen.ends_with(&format!(".{domain}")),
        None => seen == host,
    };
    let default_port = match found {
        "https" => "443",
        "http" => "80",
        _ => "",
    };
    let seen_port = url
        .port()
        .map_or_else(|| default_port.to_owned(), |port| port.to_string());
    let port_ok = port.is_none_or(|port| port == seen_port);
    let query = url.query().filter(|query| !query.is_empty());
    let text = format!(
        "{}{}",
        url.path(),
        query.map(|q| format!("?{q}")).unwrap_or_default()
    );
    let parts: Vec<&str> = path.split('*').collect();
    scheme_ok && host_ok && port_ok && glob(&parts, &text)
}

pub fn matches_url(include: &[String], exclude: &[String], href: &str) -> bool {
    let Ok(url) = url::Url::parse(href.split('#').next().unwrap_or_default()) else {
        return false;
    };
    include.iter().any(|pattern| one(pattern, &url))
        && !exclude.iter().any(|pattern| one(pattern, &url))
}

fn literal(value: &Value) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "[]".into())
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

pub fn test_js(include: &[String], exclude: &[String]) -> String {
    format!(
        "((match, href) => match({}, href) && !match({}, href))({MATCHER_JS}, String(location.href).split(\"#\")[0])",
        literal(&compiled(include)),
        literal(&compiled(exclude)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_patterns_compile_to_literal_segments() {
        assert_eq!(
            compile("https://*.example.com:8080/a/*/b").unwrap(),
            json!({ "scheme": "https", "anyHost": false, "sub": true, "host": "example.com", "port": "8080", "path": ["/a/", "/b"] })
        );
        assert_eq!(
            compile("*://*/*").unwrap(),
            json!({ "scheme": "*", "anyHost": true, "sub": false, "host": "", "port": null, "path": ["/", ""] })
        );
        assert!(compile("file:///*").is_none());
        let heavy = format!("https://example.com/{}", "*a".repeat(MAX_MATCH_STARS + 1));
        assert!(compile(&heavy).is_none(), "star-heavy patterns are refused");
    }

    #[test]
    fn the_rust_matcher_agrees_with_the_page_guard() {
        let all = |patterns: &[&str]| -> Vec<String> {
            patterns
                .iter()
                .map(|pattern| (*pattern).to_owned())
                .collect()
        };
        let cases = [
            (
                &["https://*.example.com/*"][..],
                "https://a.b.example.com/x",
                true,
            ),
            (
                &["https://*.example.com/*"][..],
                "https://example.com/",
                true,
            ),
            (
                &["https://*.example.com/*"][..],
                "https://badexample.com/",
                false,
            ),
            (
                &["https://example.com:8443/*"][..],
                "https://example.com:8443/a",
                true,
            ),
            (
                &["https://example.com:8443/*"][..],
                "https://example.com/a",
                false,
            ),
            (
                &["https://example.com/a/*/b"][..],
                "https://example.com/a/x/y/b",
                true,
            ),
            (
                &["https://example.com/a/*/b"][..],
                "https://example.com/a/b",
                false,
            ),
            (&["*://*/*"][..], "http://anything.test/?q=1", true),
            (&["*://*/*"][..], "file:///etc/hosts", false),
            (
                &["https://example.com/p?x=*"][..],
                "https://example.com/p?x=1#frag",
                true,
            ),
            (&["https://example.com/*"][..], "not a url", false),
        ];
        for (include, href, expected) in cases {
            assert_eq!(matches_url(&all(include), &[], href), expected, "{href}");
        }
        assert!(!matches_url(
            &all(&["https://*.example.com/*"]),
            &all(&["https://ads.example.com/*"]),
            "https://ads.example.com/slot",
        ));
    }

    #[test]
    fn the_rust_matcher_reads_urls_like_the_page_guard() {
        let include = vec![
            "https://*.example.com/*".to_owned(),
            "*://docs.test:8080/a/*/b".to_owned(),
        ];
        let exclude = vec!["https://*.example.com/private/*".to_owned()];
        let hit = |href: &str| matches_url(&include, &exclude, href);
        assert!(hit("https://www.example.com/page?x=1#top"));
        assert!(hit("https://example.com/"));
        assert!(!hit("https://www.example.com/private/notes"), "excluded");
        assert!(!hit("http://www.example.com/"), "the scheme must match");
        assert!(!hit("https://badexample.com/"));
        assert!(hit("http://docs.test:8080/a/x/y/b"));
        assert!(!hit("http://docs.test/a/x/b"), "the port must match");
        assert!(!hit("ftp://docs.test:8080/a/x/b"));
        assert!(!hit("not a url"));
        assert!(matches_url(
            &["https://example.com:443/*".to_owned()],
            &[],
            "https://example.com/"
        ));
    }

    #[test]
    fn the_page_guard_never_builds_a_backtracking_regex() {
        let js = test_js(
            &["https://*.example.com:8443/*".to_owned()],
            &["https://*.example.com/private/*".to_owned()],
        );
        assert!(!js.contains("RegExp") && !js.contains(".*"));
        assert!(js.contains("indexOf") && js.contains("\"8443\""));
        assert!(js.contains("/private/"));
    }
}
