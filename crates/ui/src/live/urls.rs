pub(super) fn split_url(url: &str) -> Option<(&'static str, String, Option<&str>, String)> {
    let trimmed = url.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme = if scheme.eq_ignore_ascii_case("https") {
        "https"
    } else if scheme.eq_ignore_ascii_case("http") {
        "http"
    } else {
        return None;
    };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    if rest.as_bytes().get(end) == Some(&b'\\') {
        return None;
    }
    let authority = &rest[..end];
    if authority.is_empty()
        || authority.contains('@')
        || authority
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let (raw_host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let end = after_open.find(']')?;
        let bracketed = &authority[..end + 2];
        let tail = &authority[end + 2..];
        let port = match tail {
            "" => None,
            rest => Some(rest.strip_prefix(':')?),
        };
        (bracketed, port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    let port = match port {
        None => None,
        Some(p)
            if !p.is_empty()
                && p.chars().all(|c| c.is_ascii_digit())
                && p.parse::<u16>().ok().filter(|n| *n > 0).is_some() =>
        {
            Some(p)
        }
        Some(_) => return None,
    };
    let host = raw_host.to_lowercase();
    let host_ok = if host.starts_with('[') {
        host.ends_with(']')
            && host.len() > 2
            && host[1..host.len() - 1]
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
    } else {
        !host.is_empty()
            && !host.starts_with('.')
            && !host.ends_with('.')
            && !host.contains("..")
            && host.chars().all(|c| {
                !c.is_ascii()
                    || c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || c == '.'
                    || c == '-'
            })
    };
    if !host_ok {
        return None;
    }
    let tail = &rest[end..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = if tail[..path_end].is_empty() {
        "/".to_owned()
    } else {
        tail[..path_end].to_owned()
    };
    Some((scheme, host, port, path))
}

pub(super) fn host(url: &str) -> String {
    split_url(url).map(|(_, h, _, _)| h).unwrap_or_default()
}
