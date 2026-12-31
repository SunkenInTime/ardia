use serde_json::Value;
use state::ProfileId;
use state::sync_engine::scope::{ApplyRecords, ExtractContext};
use state::sync_engine::{IndexMap, IndexSet};
use state::tabs::{is_blank_address, pin_address, pin_home_address};

use super::{PIN_HOME, PIN_TAB, home_window, offered_home, pinned_members, windows_home_first};
use crate::adapters::CycleContext;

pub(super) fn is_syncable(home: &str) -> bool {
    let web = sync_protocol::tabs::is_web_url(home) && url::Url::parse(home).is_ok();
    web || home == state::tabs::NEW_TAB_ADDRESS
}

pub(super) fn is_local_file(address: &str) -> bool {
    address
        .trim_start()
        .get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
}

pub(super) enum LocalHome {
    OwnRow,
    Blank,
    Address(String),
}

pub(super) fn local_homes(
    cx: &CycleContext,
    profile: &ProfileId,
) -> Option<IndexMap<String, LocalHome>> {
    let s = cx.view.profile_view(profile)?;
    let mut homes = IndexMap::new();
    let mut note = |key: &str, member: bool, home: Option<&str>| {
        homes.entry(key.to_owned()).or_insert_with(|| {
            match home.filter(|h| !is_blank_address(h)) {
                Some(home) if is_local_file(home) => LocalHome::Blank,
                _ if !member => LocalHome::OwnRow,
                None => LocalHome::Blank,
                Some(home) => LocalHome::Address(home.to_owned()),
            }
        });
    };
    let members = pinned_members(&s);
    let home = home_window(&s, profile);
    for w in windows_home_first(&s, home.as_ref()) {
        for id in &w.tab_ids {
            let Some(t) = s.tabs.get(id) else { continue };
            if t.profile_id == *profile && (t.pin.is_some() || members.contains(id)) {
                let home = if is_local_file(t.pin_home()) {
                    Some(t.pin_home())
                } else {
                    t.pinned_url.as_deref()
                };
                note(t.pin_key(), t.pin.is_none(), home);
            }
        }
    }
    if let Some(park) = s.persisted.parked_pins.get(profile) {
        for p in &park.tabs {
            let home = pin_home_address(p.snapshot.pinned_url.as_deref(), &p.snapshot.url);
            note(&p.id, p.group_id.is_some(), home.as_deref());
        }
    }
    Some(homes)
}

pub(super) fn came_back_without(cx: &ExtractContext, key: &str) -> bool {
    let is_there = |prefix: &str| cx.remote(&format!("{prefix}{key}")).map(|v| !v.is_null());
    is_there(PIN_TAB) == Some(true) && is_there(PIN_HOME) == Some(false)
}

pub(super) fn keep_own_over_refused(
    cx: &CycleContext,
    profile: &ProfileId,
    visible: &IndexMap<String, Value>,
    changed: &IndexSet<String>,
    records: &ApplyRecords,
) {
    let own = local_homes(cx, profile).unwrap_or_default();
    let own = |key: &str| match own.get(key.strip_prefix(PIN_HOME)?)? {
        LocalHome::Address(home) => Some(home.clone()),
        LocalHome::OwnRow | LocalHome::Blank => None,
    };
    for key in changed {
        if offered_home(visible.get(key)).is_some_and(|home| !is_syncable(&home)) {
            let agreed = records.base(key).filter(|_| !records.rebasing);
            records.settle_as(key, agreed.or_else(|| own(key).map(Value::from)));
        }
    }
}

pub(super) fn member_home(
    kept: Option<&str>,
    synced: Option<String>,
    kept_first: bool,
    page: &str,
) -> Option<String> {
    let kept = || kept.and_then(pin_address);
    let first = if kept_first {
        kept().or(synced)
    } else {
        synced.or_else(kept)
    };
    first.or_else(|| pin_address(page))
}

pub(super) fn row_home(synced: &str, kept: Option<&str>) -> Option<String> {
    pin_address(synced).or_else(|| kept.and_then(pin_address))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_synced_about_blank_never_becomes_a_pinned_home() {
        let blank = state::tabs::BLANK_ADDRESS;
        let mail = "https://mail.example/";
        assert_eq!(
            crate::adapters::pinned::synced_home(Some(&json!(blank))),
            None
        );
        assert_eq!(
            member_home(Some(blank), None, true, mail).as_deref(),
            Some(mail)
        );
        assert_eq!(
            member_home(Some(blank), None, false, mail).as_deref(),
            Some(mail)
        );
        assert_eq!(member_home(None, None, false, blank), None);
        assert_eq!(member_home(Some(blank), None, true, blank), None);
        assert_eq!(
            member_home(Some(mail), Some("https://b.example/".into()), true, blank).as_deref(),
            Some(mail)
        );
        assert_eq!(
            member_home(Some(mail), Some("https://b.example/".into()), false, blank).as_deref(),
            Some("https://b.example/")
        );
        assert_eq!(row_home(blank, Some(mail)).as_deref(), Some(mail));
        assert_eq!(row_home(blank, Some(blank)), None);
        assert_eq!(row_home(blank, None), None);
        assert_eq!(
            row_home("https://b.example/", Some(mail)).as_deref(),
            Some("https://b.example/")
        );
    }
}
