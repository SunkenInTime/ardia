use crate::url::{display_host, host_of, split_authority};

pub fn readable_host(url: &str) -> String {
    display_host(&host_of(url))
}

pub fn readable_url(url: &str) -> String {
    readable(url).unwrap_or_else(|| url.to_owned())
}

pub(crate) fn split_name(host: &str) -> (&str, &str) {
    host.find([':', '/', '?', '#', '@', '\\'])
        .and_then(|end| host.split_at_checked(end))
        .unwrap_or((host, ""))
}

fn readable(url: &str) -> Option<String> {
    let names = url.as_bytes().array_windows::<4>();
    if !names.into_iter().any(|w| w.eq_ignore_ascii_case(b"xn--")) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let (authority, tail) = split_authority(rest);
    let (user, place) = match authority.rsplit_once('@') {
        Some((user, place)) => (authority.get(..=user.len())?, place),
        None => ("", authority),
    };
    let (host, port) = place
        .find(':')
        .and_then(|at| place.split_at_checked(at))
        .unwrap_or((place, ""));
    let shown = format!("{scheme}://{user}{}{port}{tail}", display_host(host));
    let same = url::Url::parse(&shown).ok()? == url::Url::parse(url).ok()?;
    same.then_some(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(shown: &str) -> String {
        url::Url::parse(shown).expect("an address").to_string()
    }

    #[test]
    fn letters_of_real_languages_are_readable() {
        for host in [
            "å.dk",
            "æ.dk",
            "ø.dk",
            "åå.dk",
            "blåbær.dk",
            "smørrebrød.dk",
            "gråbrødre.dk",
            "www.gåsen.dk",
            "aarhus-å.dk",
            "københavn.com",
            "shop.rødgrød.dk",
            "ålesund.no",
            "malmö.se",
            "björk.is",
            "þing.is",
            "bücher.de",
            "français.fr",
            "español.es",
            "łódź.pl",
            "čeština.cz",
            "győr.hu",
            "l·l.cat",
            "tiếngviệt.vn",
            "пример.рф",
            "ελλάδα.gr",
            "例え.jp",
            "한국.kr",
        ] {
            for shown in [
                format!("https://{host}/"),
                format!("http://{host}:8080/a%20b?q=xn--5ca.dk#ø"),
                format!("https://me:pw@{host}/sti/"),
            ] {
                let url = stored(&shown);
                assert!(url.contains("xn--"), "{url}");
                let readable = readable_url(&url);
                assert!(readable.contains(host), "{readable}");
                assert_eq!(stored(&readable), url, "leads to the same page");
                assert_eq!(readable_url(&readable), readable);
            }
            assert_eq!(
                readable_host(&stored(&format!("https://{host}/"))),
                host.trim_start_matches("www.")
            );
        }
    }

    #[test]
    fn lookalikes_stay_encoded() {
        for host in [
            "аpple.com",
            "аррӏе.com",
            "gοogle.net",
            "gøøgle.com",
            "påypal.com",
            "påypal.com:444",
            "faceboøk.com",
            "www.gøøgle.com",
            "login.gøøgle.com",
            "аmazon.com",
            "þing.dk",
            "straße.de",
            "ικα.com",
            "օս.com",
            "ทน.com",
            "aノb.com",
            "ー.jp",
            "пα.com",
            "ə.com.xn--zz",
            "sıgnə.dk",
            "l·l.dk",
            "blåbærа.dk",
            "smørrеbrød.dk",
        ] {
            let Ok(parsed) = url::Url::parse(&format!("https://{host}/konto?a=1")) else {
                continue;
            };
            let url = parsed.to_string();
            assert!(url.contains("xn--"), "{url}");
            assert_eq!(readable_url(&url), url, "{host}");
            assert!(readable_host(&url).is_ascii(), "{host}");
        }
    }

    #[test]
    fn only_the_host_of_a_web_address_changes() {
        for url in [
            "",
            "xn--5ca.dk",
            "https://example.com/xn--5ca.dk?u=https://xn--5ca.dk/",
            "https://xn--5ca.dk@example.com/",
            "file:///Users/me/xn--5ca.dk",
            "ardia://settings/xn--5ca",
            "javascript:alert('xn--5ca.dk')",
            "data:text/html,xn--5ca.dk",
            "https://xn--/",
            "https://xn--zzzzzzzz.dk/",
            "https://[::1]/xn--5ca",
        ] {
            assert_eq!(readable_url(url), url);
        }
        assert_eq!(
            readable_url("https://xn--5ca.dk/xn--5ca?b=xn--5ca.dk"),
            "https://å.dk/xn--5ca?b=xn--5ca.dk"
        );
    }

    #[test]
    fn every_readable_address_leads_to_the_stored_page() {
        let letters: Vec<char> = ('\u{a1}'..='\u{24f}')
            .chain('\u{370}'..='\u{52f}')
            .chain('\u{1e00}'..='\u{1eff}')
            .collect();
        let mut readable = 0;
        for letter in letters {
            for host in [
                format!("a{letter}b.dk"),
                format!("{letter}.dk"),
                format!("a{letter}b.com"),
            ] {
                let Ok(parsed) = url::Url::parse(&format!("https://{host}/")) else {
                    continue;
                };
                let shown = readable_url(parsed.as_str());
                assert_eq!(url::Url::parse(&shown).as_ref(), Ok(&parsed), "{host}");
                let lookalike =
                    crate::host_idn::host_spoof_reason(parsed.host_str().unwrap_or("")).is_some();
                assert!(
                    !lookalike || shown == parsed.as_str(),
                    "{host} is a lookalike"
                );
                readable += usize::from(shown != parsed.as_str());
            }
        }
        assert!(readable > 300, "{readable}");
    }
}
