use super::model::HiddenElement;

pub(super) fn exact_http_origin(url: &str) -> Option<(&'static str, String, Option<&str>)> {
    let trimmed = url.trim();
    let lower = trimmed.get(..8).unwrap_or(trimmed).to_ascii_lowercase();
    let scheme = if lower.starts_with("https://") {
        "https"
    } else if lower.starts_with("http://") {
        "http"
    } else {
        return None;
    };
    let rest = &trimmed[scheme.len() + 3..];
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port.is_empty()
        || host_port
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let (raw_host, port) = if let Some(after_open) = host_port.strip_prefix('[') {
        let end = after_open.find(']')?;
        let bracketed = &host_port[..end + 2];
        let tail = &host_port[end + 2..];
        let port = match tail {
            "" => None,
            rest => Some(rest.strip_prefix(':')?),
        };
        (bracketed, port)
    } else {
        match host_port.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (host_port, None),
        }
    };
    if raw_host.is_empty() || raw_host.contains(':') && !raw_host.starts_with('[') {
        return None;
    }
    let port = match port {
        None | Some("") => None,
        Some(p)
            if p.chars().all(|c| c.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n > 0) =>
        {
            (!matches!((scheme, p), ("https", "443") | ("http", "80"))).then_some(p)
        }
        Some(_) => return None,
    };
    Some((scheme, raw_host.to_ascii_lowercase(), port))
}

pub fn site_origin(url: &str) -> Option<String> {
    let (scheme, host, port) = exact_http_origin(url)?;
    Some(match port {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

pub fn hiding_host(url: &str) -> Option<String> {
    let (_, host, _) = exact_http_origin(url)?;
    let host = host.strip_suffix('.').unwrap_or(&host).to_owned();
    let valid = !host.is_empty()
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains("..")
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    valid.then_some(host)
}

pub fn covers_host(rule_host: &str, host: &str) -> bool {
    host == rule_host || host.ends_with(&format!(".{rule_host}"))
}

pub fn parse_hiding_filter(filter: &str, session: bool) -> Option<HiddenElement> {
    let (host, selector) = filter.split_once("##")?;
    let host_ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    let selector_ok = !selector.is_empty()
        && !selector.starts_with(['+', '^', ' ', '\t', '\n'])
        && !selector.contains("/*")
        && !selector.chars().any(|c| {
            matches!(c, '{' | '}' | '\u{7f}' | '\u{85}' | '\u{2028}' | '\u{2029}') || c < ' '
        });
    (host_ok && selector_ok).then(|| HiddenElement {
        filter: filter.to_owned(),
        host: host.to_owned(),
        selector: selector.to_owned(),
        session,
    })
}
