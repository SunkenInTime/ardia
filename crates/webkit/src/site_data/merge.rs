use std::collections::{BTreeMap, HashSet};

use state::model::PageEngine;

use super::google_login::keep_google_logins_whole;
use super::{
    Base, PageCookie, StorageItems, bare_domain, classify_drm_storage, cookie_expiry_minute,
    cookie_fingerprint, cookie_map, covered_by, storage_fingerprint, storage_map,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceWins {
    pub one_side_missing: bool,
    pub both_present_within: Vec<String>,
}

impl SourceWins {
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn when_one_side_missing(wins: bool) -> Self {
        Self {
            one_side_missing: wins,
            both_present_within: Vec::new(),
        }
    }

    fn decides(&self, source: Option<&PageCookie>, dest: Option<&PageCookie>) -> bool {
        match (source, dest) {
            (Some(source), Some(_)) => self.overrides(source),
            _ => self.one_side_missing,
        }
    }

    fn overrides(&self, source: &PageCookie) -> bool {
        covered_by(&source.domain, &self.both_present_within)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CarryCause {
    Sync,
    PageMove,
}

impl CarryCause {
    pub fn source_wins(
        self,
        newer: bool,
        to: PageEngine,
        open_in_dest: bool,
        site: &str,
    ) -> SourceWins {
        let moving_in = self == Self::PageMove && to == PageEngine::Webkit && !open_in_dest;
        SourceWins {
            one_side_missing: newer,
            both_present_within: if moving_in {
                vec![bare_domain(site)]
            } else {
                Vec::new()
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteReach {
    OwnStorage,
    EveryContainer,
}

fn cookie_base_expired(fingerprint: &str, now_seconds: f64) -> bool {
    fingerprint
        .rsplit_once('|')
        .and_then(|(_, minute)| minute.parse::<i64>().ok())
        .is_some_and(|minute| minute as f64 * 60.0 <= now_seconds)
}

#[allow(clippy::too_many_arguments)]
pub fn merge_site_cookies(
    source: &[PageCookie],
    dest: &[PageCookie],
    base: &Base,
    webkit_expiries: &mut BTreeMap<String, i64>,
    now_seconds: f64,
    source_wins: SourceWins,
    to: PageEngine,
    webkit_drops_count: impl Fn(&str) -> bool,
) -> Merged<PageCookie> {
    let source = cookie_map(source, now_seconds);
    let dest = cookie_map(dest, now_seconds);
    let mut merged = merge_into(
        &source,
        &dest,
        base,
        cookie_fingerprint,
        |source, dest| {
            (to == PageEngine::Webkit || source.is_some()) && source_wins.decides(source, dest)
        },
        |source| source_wins.overrides(source),
        |key| {
            to == PageEngine::Webkit
                || (webkit_drops_count(key)
                    && !webkit_expiries
                        .get(key)
                        .is_some_and(|minute| *minute as f64 * 60.0 <= now_seconds)
                    && !base
                        .get(key)
                        .is_some_and(|fp| cookie_base_expired(fp, now_seconds)))
        },
        |key| to == PageEngine::Chromium || webkit_drops_count(key),
    );
    merged.divergent.retain(|key| {
        source
            .get(key)
            .zip(dest.get(key))
            .is_some_and(|(s, d)| s.value != d.value)
    });
    let (webkit, chromium) = if to == PageEngine::Chromium {
        (&source, &dest)
    } else {
        (&dest, &source)
    };
    for (key, cookie) in webkit {
        if let Some(other) = chromium.get(key)
            && cookie.value == other.value
            && cookie.expires < other.expires
            && let Some(minute) = cookie_expiry_minute(cookie)
        {
            webkit_expiries.insert(key.clone(), minute);
        } else {
            webkit_expiries.remove(key);
        }
    }
    if to == PageEngine::Chromium {
        merged.put.retain(|(key, source)| {
            let Some(dest) = dest.get(key) else {
                return true;
            };
            let replace = if source.value != dest.value {
                webkit_drops_count(key)
            } else {
                !source.session
                    && source.expires > 0.0
                    && (dest.session || source.expires > dest.expires)
            };
            if !replace {
                merged.base.insert(key.clone(), cookie_fingerprint(dest));
            }
            replace
        });
    }
    keep_google_logins_whole(&mut merged, &source, &dest, base, |key| {
        to == PageEngine::Webkit || webkit_drops_count(key)
    });
    merged
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged<T> {
    pub put: Vec<(String, T)>,
    pub drop: Vec<(String, T)>,
    pub divergent: Vec<String>,
    pub base: Base,
    pub conflicts: u64,
    pub held: u64,
    pub skipped_drm: u64,
}

#[allow(clippy::too_many_arguments)]
pub fn merge_into<T: Clone>(
    source: &BTreeMap<String, T>,
    dest: &BTreeMap<String, T>,
    base: &Base,
    fingerprint: impl Fn(&T) -> String,
    source_wins: impl Fn(Option<&T>, Option<&T>) -> bool,
    source_overrides: impl Fn(&T) -> bool,
    source_drops_count: impl Fn(&str) -> bool,
    dest_drops_count: impl Fn(&str) -> bool,
) -> Merged<T> {
    let mut merged = Merged {
        put: Vec::new(),
        drop: Vec::new(),
        divergent: Vec::new(),
        base: base.clone(),
        conflicts: 0,
        held: 0,
        skipped_drm: 0,
    };
    let mut keys: Vec<&String> = Vec::new();
    let mut seen: HashSet<&String> = HashSet::new();
    for key in source.keys().chain(dest.keys()).chain(base.keys()) {
        if seen.insert(key) {
            keys.push(key);
        }
    }
    for key in keys {
        let s = source.get(key);
        let d = dest.get(key);
        let sf = s.map(&fingerprint);
        let df = d.map(&fingerprint);
        let bf = base.get(key).cloned();
        if sf == df {
            match sf {
                None => {
                    merged.base.remove(key);
                }
                Some(f) => {
                    merged.base.insert(key.clone(), f);
                }
            }
            continue;
        }
        let restore_dest = s.is_some() && d.is_none() && bf.is_some() && !dest_drops_count(key);
        let overridden = matches!((s, d), (Some(s), Some(_)) if source_overrides(s));
        if !restore_dest && !overridden && sf == bf {
            merged.divergent.push(key.clone());
            continue;
        }
        if s.is_none() && !source_drops_count(key) {
            merged.held += 1;
            merged.divergent.push(key.clone());
            continue;
        }
        if restore_dest {
            merged.held += 1;
        } else if df != bf && sf != bf {
            merged.conflicts += 1;
            if !source_wins(s, d) {
                merged.divergent.push(key.clone());
                continue;
            }
        }
        if let Some(s) = s {
            merged.put.push((key.clone(), s.clone()));
        } else if let Some(d) = d {
            merged.drop.push((key.clone(), d.clone()));
        }
        match sf {
            None => {
                merged.base.remove(key);
            }
            Some(f) => {
                merged.base.insert(key.clone(), f);
            }
        }
    }
    merged
}

pub fn merge_site_storage(
    source: &StorageItems,
    dest: &StorageItems,
    base: &Base,
    wins: bool,
    to: PageEngine,
    webkit_can_drop: bool,
) -> Merged<String> {
    let mut source_map = storage_map(source);
    let mut dest_map = storage_map(dest);
    let mut drm_keys = HashSet::new();
    let mut skipped_drm = 0u64;
    for (k, v) in &source_map {
        if classify_drm_storage(k, v).is_engine_specific() {
            drm_keys.insert(k.clone());
            skipped_drm += 1;
        }
    }
    for (k, v) in &dest_map {
        if classify_drm_storage(k, v).is_engine_specific() {
            drm_keys.insert(k.clone());
        }
    }
    let mut filtered_base = base.clone();
    for key in &drm_keys {
        source_map.remove(key);
        dest_map.remove(key);
        filtered_base.remove(key);
    }
    let mut merged = merge_into(
        &source_map,
        &dest_map,
        &filtered_base,
        |value| storage_fingerprint(value),
        |_, _| wins,
        |_| false,
        |_| to == PageEngine::Webkit || webkit_can_drop,
        |_| to == PageEngine::Chromium || webkit_can_drop,
    );
    if !merged.divergent.is_empty() {
        for (key, _) in merged.put.drain(..).chain(merged.drop.drain(..)) {
            if let Some(shared) = filtered_base.remove(&key) {
                merged.base.insert(key.clone(), shared);
            } else {
                merged.base.remove(&key);
            }
            merged.divergent.push(key);
        }
    }
    merged.skipped_drm = skipped_drm;
    merged
}

#[cfg(test)]
mod storage_tests {
    use super::*;

    fn snapshot(first: &str, second: &str) -> StorageItems {
        [("token", first), ("refresh", second)]
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    }

    fn fingerprints(items: &StorageItems) -> Base {
        items
            .iter()
            .map(|(key, value)| (key.clone(), storage_fingerprint(value)))
            .collect()
    }

    #[test]
    fn a_rotated_refresh_value_never_gets_another_logins_token() {
        let shared = fingerprints(&snapshot("first", "first"));
        let source = snapshot("second", "second");
        let dest = snapshot("first", "first-rotated");
        for to in [PageEngine::Chromium, PageEngine::Webkit] {
            let held = merge_site_storage(&source, &dest, &shared, false, to, true);
            assert!(held.put.is_empty() && held.drop.is_empty(), "{held:?}");
            assert_eq!(held.base, shared);
            assert_eq!(held.conflicts, 1);
            let retry = merge_site_storage(&source, &dest, &held.base, true, to, true);
            assert_eq!(storage_map(&retry.put), storage_map(&source));
            assert_eq!(retry.base, fingerprints(&source));
        }
    }

    #[test]
    fn storage_moves_as_one_snapshot_and_records_only_shared_values() {
        let states: Vec<_> = ["", "a", "b", "c"]
            .into_iter()
            .flat_map(|x| ["", "a", "b", "c"].map(|y| snapshot(x, y)))
            .collect();
        for previous in &states {
            let before = fingerprints(previous);
            for source in &states {
                for dest in &states {
                    for to in [PageEngine::Chromium, PageEngine::Webkit] {
                        for flags in 0..4 {
                            let wins = flags & 1 != 0;
                            let checked = flags & 2 != 0;
                            let merged =
                                merge_site_storage(source, dest, &before, wins, to, checked);
                            let mut after = storage_map(dest);
                            after.extend(merged.put);
                            for (key, _) in merged.drop {
                                after.remove(&key);
                            }
                            let source = storage_map(source);
                            assert!(after == source || after == storage_map(dest));
                            for key in ["token", "refresh"] {
                                let shared = if source.get(key) == after.get(key) {
                                    after.get(key).map(|value| storage_fingerprint(value))
                                } else {
                                    before.get(key).cloned()
                                };
                                assert_eq!(merged.base.get(key), shared.as_ref());
                            }
                            if previous == dest && (to == PageEngine::Webkit || checked) {
                                assert_eq!(after, source);
                            }
                            if to == PageEngine::Chromium && !checked {
                                assert!(dest.iter().all(|(key, _)| after.contains_key(key)));
                            }
                        }
                    }
                }
            }
        }
    }
}
