use std::collections::{BTreeMap, BTreeSet};

use super::{Base, Merged, PageCookie, cookie_fingerprint, domain_of_key};

const SESSION: &str = "SID";
const COMPANIONS: [&str; 23] = [
    "HSID",
    "SSID",
    "APISID",
    "SAPISID",
    "LSID",
    "OSID",
    "SIDCC",
    "LOGIN_INFO",
    "__Secure-OSID",
    "__Secure-1PSID",
    "__Secure-3PSID",
    "__Secure-1PAPISID",
    "__Secure-3PAPISID",
    "__Secure-1PSIDTS",
    "__Secure-3PSIDTS",
    "__Secure-1PSIDRTS",
    "__Secure-3PSIDRTS",
    "__Secure-1PSIDCC",
    "__Secure-3PSIDCC",
    "__Host-1PLSID",
    "__Host-3PLSID",
    "__Secure-1PLSID",
    "__Secure-3PLSID",
];

fn name_of_key(key: &str) -> &str {
    key.split('\u{1}').next().unwrap_or("")
}

fn google_site(domain: &str) -> Option<&str> {
    let bare = domain.trim_start_matches('.');
    let mut at = 0;
    for label in bare.split('.') {
        let rest = bare.get(at + label.len() + 1..).unwrap_or("");
        if matches!(label, "google" | "youtube")
            && match rest.split('.').collect::<Vec<_>>()[..] {
                ["com" | "cat"] => true,
                [country] | ["co" | "com", country] => country.len() == 2,
                _ => false,
            }
        {
            return Some(&bare[at..]);
        }
        at += label.len() + 1;
    }
    None
}

fn session_site(key: &str) -> Option<&str> {
    let domain = domain_of_key(key);
    google_site(domain).filter(|site| {
        name_of_key(key) == SESSION
            && domain.trim_start_matches('.') == *site
            && key.ends_with("\u{1}/")
    })
}

pub fn follows_google_session(session: &str, key: &str) -> bool {
    session_site(session).is_some_and(|site| {
        COMPANIONS.contains(&name_of_key(key)) && google_site(domain_of_key(key)) == Some(site)
    })
}

fn only_expiry_changed(
    session: &str,
    source: &BTreeMap<String, PageCookie>,
    dest: &BTreeMap<String, PageCookie>,
    base: &Base,
) -> bool {
    let ((Some(left), None) | (None, Some(left))) = (source.get(session), dest.get(session)) else {
        return false;
    };
    let left = cookie_fingerprint(left);
    let value = |fingerprint: &str| {
        fingerprint
            .rsplit_once('|')
            .map(|(value, _)| value.to_owned())
    };
    base.get(session)
        .is_some_and(|shared| *shared != left && value(shared) == value(&left))
}

pub(super) fn keep_google_logins_whole(
    merged: &mut Merged<PageCookie>,
    source: &BTreeMap<String, PageCookie>,
    dest: &BTreeMap<String, PageCookie>,
    base: &Base,
    may_replace: impl Fn(&str) -> bool,
) {
    let differs = |key: &str| {
        source.get(key).map(|cookie| &cookie.value) != dest.get(key).map(|cookie| &cookie.value)
    };
    let keys: BTreeSet<&String> = source.keys().chain(dest.keys()).collect();
    for session in keys.iter().filter(|key| session_site(key).is_some()) {
        if !differs(session) {
            continue;
        }
        let writes = |merged: &Merged<PageCookie>, key: &str| {
            merged
                .put
                .iter()
                .chain(&merged.drop)
                .any(|(written, _)| written == key)
        };
        let moves = writes(merged, session);
        let signs_out = moves && !source.contains_key(*session);
        if !signs_out && only_expiry_changed(session, source, dest, base) {
            continue;
        }
        for key in keys
            .iter()
            .filter(|key| follows_google_session(session, key) && differs(key))
        {
            if writes(merged, key) == moves {
                continue;
            }
            if !moves {
                hold_back(merged, base, key);
            } else if !dest.contains_key(*key) || may_replace(key) {
                merged.divergent.retain(|other| other != *key);
                if let Some(cookie) = source.get(*key) {
                    merged.put.push(((*key).clone(), cookie.clone()));
                    merged
                        .base
                        .insert((*key).clone(), cookie_fingerprint(cookie));
                } else if let Some(cookie) = dest.get(*key) {
                    merged.drop.push(((*key).clone(), cookie.clone()));
                    merged.base.remove(*key);
                }
            }
        }
    }
}

pub fn hold_back(merged: &mut Merged<PageCookie>, base: &Base, key: &str) {
    merged.put.retain(|(other, _)| other != key);
    merged.drop.retain(|(other, _)| other != key);
    match base.get(key) {
        Some(shared) => merged.base.insert(key.to_owned(), shared.clone()),
        None => merged.base.remove(key),
    };
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use state::model::PageEngine;

    use super::super::{SourceWins, cookie_map, merge_site_cookies};
    use super::*;

    const LOGIN: [(&str, &str); 4] = [
        ("SID", ".google.com"),
        ("__Secure-1PSID", ".google.com"),
        ("SIDCC", ".google.com"),
        ("LSID", "accounts.google.com"),
    ];

    fn cookie(name: &str, domain: &str, value: &str) -> PageCookie {
        PageCookie {
            name: name.to_owned(),
            value: value.to_owned(),
            domain: domain.to_owned(),
            path: "/".to_owned(),
            expires: 2_000_000_000.0,
            secure: true,
            ..PageCookie::default()
        }
    }

    fn login(session: &str, refreshed: usize, missing: usize) -> Vec<PageCookie> {
        LOGIN
            .iter()
            .enumerate()
            .filter(|(at, _)| (missing >> at) & 1 == 0)
            .map(|(at, (name, domain))| {
                let value = if (refreshed >> at) & 1 == 1 {
                    format!("{session}:refreshed")
                } else {
                    session.to_owned()
                };
                cookie(name, domain, &value)
            })
            .collect()
    }

    fn base_of(cookies: &[PageCookie]) -> Base {
        cookie_map(cookies, 1.0)
            .iter()
            .map(|(key, cookie)| (key.clone(), cookie_fingerprint(cookie)))
            .collect()
    }

    fn carry(
        source: &[PageCookie],
        dest: &[PageCookie],
        base: &Base,
        newer: bool,
        to: PageEngine,
        checked: bool,
    ) -> (Vec<PageCookie>, Base) {
        let merged = merge_site_cookies(
            source,
            dest,
            base,
            &mut BTreeMap::new(),
            1.0,
            SourceWins::when_one_side_missing(newer),
            to,
            |_| checked,
        );
        let mut jar = cookie_map(dest, 1.0);
        jar.extend(merged.put);
        for (key, _) in merged.drop {
            jar.remove(&key);
        }
        (jar.into_values().collect(), merged.base)
    }

    fn values(cookies: &[PageCookie], keep: impl Fn(&str) -> bool) -> BTreeMap<String, String> {
        cookies
            .iter()
            .filter(|cookie| keep(&cookie.name))
            .map(|cookie| (cookie.name.clone(), cookie.value.clone()))
            .collect()
    }

    fn elsewhere(cookies: &[PageCookie]) -> Vec<PageCookie> {
        cookies
            .iter()
            .map(|cookie| PageCookie {
                domain: cookie.domain.replace("google", "example"),
                ..cookie.clone()
            })
            .collect()
    }

    fn broken(
        source: &[PageCookie],
        dest: &[PageCookie],
        after: &[PageCookie],
        plain: &[PageCookie],
    ) -> bool {
        let is_login = |name: &str| name != "PREF";
        let session = |cookies: &[PageCookie]| values(cookies, |name| name == SESSION);
        let expected = if session(source) == session(dest) {
            plain
        } else if session(after) == session(source) {
            source
        } else {
            dest
        };
        values(after, is_login) != values(expected, is_login)
            || values(after, |name| name == "PREF") != values(plain, |name| name == "PREF")
            || session(after) != session(plain)
    }

    fn honest(source: &[PageCookie], after: &[PageCookie], start: &Base, shared: &Base) -> bool {
        let (source, after) = (base_of(source), base_of(after));
        source
            .keys()
            .chain(after.keys())
            .chain(start.keys())
            .all(|key| {
                let expected = if source.get(key) == after.get(key) {
                    &source
                } else {
                    start
                };
                shared.get(key) == expected.get(key)
            })
    }

    #[test]
    fn a_google_login_carries_whole_or_not_at_all() {
        let states = |other: &str| {
            let mut states = vec![Vec::new()];
            states.extend((0..16).map(|refreshed| login("first", refreshed, 0)));
            states.extend((0..8).map(|missing| login(other, 0, missing << 1)));
            states
        };
        let mut cases = 0;
        let mut wrong = Vec::new();
        for mut base in [Vec::new(), login("first", 0, 0)] {
            base.push(cookie("PREF", ".google.com", "shared"));
            for from_source in states("second") {
                for from_dest in states("third") {
                    for unrelated in [0, 3] {
                        let mut source = from_source.clone();
                        let mut dest = from_dest.clone();
                        for (jar, bit, own) in [(&mut source, 1, "s"), (&mut dest, 2, "d")] {
                            let value = if unrelated & bit == 0 { "shared" } else { own };
                            jar.push(cookie("PREF", ".google.com", value));
                        }
                        for (to, back) in [
                            (PageEngine::Chromium, PageEngine::Webkit),
                            (PageEngine::Webkit, PageEngine::Chromium),
                        ] {
                            for flags in 0..8 {
                                let (newer, checked, later) =
                                    (flags & 1 == 1, flags & 2 == 2, flags & 4 == 4);
                                let start = base_of(&base);
                                let (after, shared) =
                                    carry(&source, &dest, &start, newer, to, checked);
                                let plain = carry(
                                    &elsewhere(&source),
                                    &elsewhere(&dest),
                                    &base_of(&elsewhere(&base)),
                                    newer,
                                    to,
                                    checked,
                                )
                                .0;
                                let shared_elsewhere = shared
                                    .iter()
                                    .map(|(key, value)| {
                                        (key.replace("google", "example"), value.clone())
                                    })
                                    .collect();
                                let returned =
                                    carry(&after, &source, &shared, later, back, checked).0;
                                let plain_return = carry(
                                    &elsewhere(&after),
                                    &elsewhere(&source),
                                    &shared_elsewhere,
                                    later,
                                    back,
                                    checked,
                                )
                                .0;
                                cases += 1;
                                if !honest(&source, &after, &start, &shared)
                                    || broken(&source, &dest, &after, &plain)
                                    || broken(&after, &source, &returned, &plain_return)
                                {
                                    wrong.push(format!(
                                        "to {to:?} newer {newer} checked {checked} later {later}\n  source {:?}\n  dest {:?}\n  after {:?}\n  back {:?}",
                                        values(&source, |_| true),
                                        values(&dest, |_| true),
                                        values(&after, |_| true),
                                        values(&returned, |_| true),
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 2 * 25 * 25 * 2 * 2 * 8);
        assert!(
            wrong.is_empty(),
            "{} of {cases} broken:\n{}",
            wrong.len(),
            wrong[..wrong.len().min(6)].join("\n")
        );
    }

    #[test]
    fn a_google_switch_and_sign_out_carry_over_despite_refreshed_cookies() {
        let base = base_of(&login("first", 0, 0));
        for refreshed in 0..8 {
            let dest = login("first", refreshed << 1, 0);
            for source in [login("second", 0, 0), Vec::new()] {
                let (after, shared) =
                    carry(&source, &dest, &base, true, PageEngine::Chromium, true);
                assert_eq!(values(&after, |_| true), values(&source, |_| true));
                for newer in [false, true] {
                    let back = carry(&after, &source, &shared, newer, PageEngine::Webkit, false).0;
                    assert_eq!(values(&back, |_| true), values(&source, |_| true));
                }
            }
        }
    }

    #[test]
    fn an_unrelated_conflict_never_blocks_a_switch_or_a_sign_out() {
        let set = |domain: &str, cookies: &[(&str, &str)]| {
            cookies
                .iter()
                .map(|(name, value)| cookie(name, domain, value))
                .collect::<Vec<_>>()
        };
        type Case<'a> = &'a [(&'a str, &'a str)];
        let cases: [(&str, Case, Case, Case, Case); 2] = [
            (
                ".google.com",
                &[("SID", "first"), ("PREF", "base")],
                &[("SID", "first"), ("PREF", "dest")],
                &[("SID", "second"), ("LSID", "second"), ("PREF", "source")],
                &[("SID", "second"), ("LSID", "second"), ("PREF", "dest")],
            ),
            (
                ".example.com",
                &[("visit", "0"), ("user", "a"), ("logged_in", "yes")],
                &[("visit", "dest"), ("user", "a"), ("logged_in", "yes")],
                &[("visit", "source"), ("logged_in", "no")],
                &[("visit", "dest"), ("logged_in", "no")],
            ),
        ];
        for (domain, base, dest, source, expected) in cases {
            let base = base_of(&set(domain, base));
            let (after, _) = carry(
                &set(domain, source),
                &set(domain, dest),
                &base,
                true,
                PageEngine::Chromium,
                true,
            );
            assert_eq!(
                values(&after, |_| true),
                values(&set(domain, expected), |_| true)
            );
        }
    }

    #[test]
    fn a_later_session_expiry_brings_back_no_more_than_before() {
        let base = login("first", 0, 0);
        let mut signed_in = base.clone();
        signed_in[0].expires += 86_400.0;
        for (source, dest, newer, to) in [
            (&signed_in, &Vec::new(), true, PageEngine::Chromium),
            (&Vec::new(), &signed_in, false, PageEngine::Webkit),
        ] {
            let after = carry(source, dest, &base_of(&base), newer, to, true).0;
            assert_eq!(
                values(&after, |_| true).into_keys().collect::<Vec<_>>(),
                ["SID"]
            );
        }
    }

    #[test]
    fn a_session_cookie_on_another_path_decides_nothing() {
        let scoped = |value: &str| PageCookie {
            path: "/scope".to_owned(),
            ..cookie("SID", ".google.com", value)
        };
        let sid = |value: &str| cookie("SID", ".google.com", value);
        let hsid = cookie("HSID", ".google.com", "second");
        let base = base_of(&[sid("first"), scoped("scoped-first")]);
        let source = [sid("second"), scoped("scoped-first"), hsid.clone()];
        let dest = [sid("first"), scoped("scoped-third")];
        let after = carry(&source, &dest, &base, false, PageEngine::Chromium, true).0;
        let expected = [sid("second"), scoped("scoped-third"), hsid];
        assert_eq!(cookie_map(&after, 1.0), cookie_map(&expected, 1.0));
    }

    #[test]
    fn only_google_sites_have_a_google_login() {
        for (domain, site) in [
            (".google.com", Some("google.com")),
            ("accounts.google.com", Some("google.com")),
            (".google.co.in", Some("google.co.in")),
            (".google.de", Some("google.de")),
            ("www.youtube.com", Some("youtube.com")),
            (".notgoogle.com", None),
            (".google.example.com", None),
            ("google.com.example.net", None),
            ("google", None),
            ("", None),
        ] {
            assert_eq!(google_site(domain), site, "{domain}");
        }
    }
}
