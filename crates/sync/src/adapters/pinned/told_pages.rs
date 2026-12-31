use std::collections::{HashMap, HashSet};

use serde_json::Value;
use state::actions::{away_from_home, same_address};
use state::sync_engine::IndexMap;
use state::sync_engine::title_rest::TITLE_REST_MS;
use state::tabs::Tab;
use state::{BrowserState, ProfileId};

use super::{PIN_TAB, home_window, pinned_members, windows_home_first};
use crate::adapters::CycleContext;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Page {
    url: String,
    title: String,
}

type Sent = (String, Page);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Told {
    copy: String,
    page: Page,
    titled_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Agreed,
    Held,
    Rests,
    Goes,
}

impl Told {
    fn next(told: Option<&Told>, (copy, here): &Sent, shared: &Page, now: i64) -> Next {
        if here == shared {
            return Next::Agreed;
        }
        let Some(told) = told.filter(|told| {
            told.page.url == here.url && (told.copy == *copy || here.url == shared.url)
        }) else {
            return Next::Goes;
        };
        let rests = |at: i64| (at..at.saturating_add(TITLE_REST_MS)).contains(&now);
        let answered = told.page == *here || here.url != shared.url;
        if answered {
            Next::Held
        } else if told.titled_at.is_some_and(rests) {
            Next::Rests
        } else {
            Next::Goes
        }
    }

    fn look(told: Option<&mut Told>, here: &Sent, shared: &Page, now: i64) -> Next {
        let next = Told::next(told.as_deref(), here, shared, now);
        if let (Next::Held | Next::Rests, Some(told)) = (next, told) {
            told.copy.clone_from(&here.0);
        }
        next
    }

    fn after(before: Option<&Told>, (copy, page): Sent, sent_at: Option<i64>) -> Told {
        let same_page = before.filter(|told| told.page.url == page.url);
        Told {
            titled_at: same_page.and_then(|told| sent_at.or(told.titled_at)),
            page,
            copy,
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct ToldPages {
    pages: HashMap<String, Told>,
    titles_rest: bool,
}

fn with_told<T>(
    cx: &CycleContext,
    profile: &ProfileId,
    prefix: &str,
    f: impl FnOnce(&mut HashMap<String, Told>) -> T,
) -> T {
    with_slot(cx, profile, prefix, |told| f(&mut told.pages))
}

fn with_slot<T>(
    cx: &CycleContext,
    profile: &ProfileId,
    prefix: &str,
    f: impl FnOnce(&mut ToldPages) -> T,
) -> T {
    let slot = format!("told-pages:{prefix}{}", profile.as_str());
    cx.memory.lock().update(&slot, f)
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Pages {
    pub seen: HashMap<String, String>,
    pub from_sync: HashMap<String, HashSet<String>>,
}

fn pages_slot(profile: &ProfileId) -> String {
    format!("open-tab-pages:{}", profile.as_str())
}

pub(super) fn with_pages<T>(
    cx: &CycleContext,
    profile: &ProfileId,
    f: impl FnOnce(&mut Pages) -> T,
) -> T {
    cx.memory.lock().update(&pages_slot(profile), f)
}

pub(super) fn forget_pages(cx: &CycleContext, profile: &ProfileId) {
    with_pages(cx, profile, std::mem::take);
}

#[derive(Clone, Default, PartialEq)]
pub struct HeldPages(HashMap<String, String>);

impl HeldPages {
    pub(super) fn has(&self, tab: &Tab) -> bool {
        self.0.get(tab.id.as_str()) == Some(&tab.url)
    }

    pub(super) fn keeps(
        &self,
        tab: &Tab,
        was: Option<Value>,
        record: (&Option<String>, &str),
    ) -> bool {
        self.has(tab) || away_from_home(tab) && !brings_a_page(was, record)
    }
}

fn in_folder(record: &Value) -> bool {
    record.get("g").is_some_and(|g| !g.is_null())
}

fn brings_a_page(was: Option<Value>, (group, url): (&Option<String>, &str)) -> bool {
    let Some(was) = was.filter(|was| !was.is_null()) else {
        return true;
    };
    let known = was.get("u").and_then(Value::as_str);
    in_folder(&was) != group.is_some() || known.is_none_or(|known| !same_address(known, url))
}

fn held_slot(prefix: &str, profile: &ProfileId) -> String {
    format!("held-pages:{prefix}{}", profile.as_str())
}

pub(super) fn held_pages(cx: &CycleContext, profile: &ProfileId) -> HeldPages {
    let slot = held_slot(PIN_TAB, profile);
    cx.memory.lock().read::<HeldPages>(&slot).clone()
}

pub(super) fn a_page_waits(cx: &CycleContext, profile: &ProfileId, prefix: &str) -> bool {
    let told = format!("told-pages:{prefix}{}", profile.as_str());
    let held = held_slot(prefix, profile);
    let mut memory = cx.memory.lock();
    memory.read::<ToldPages>(&told).titles_rest || !memory.read::<HeldPages>(&held).0.is_empty()
}

pub(super) struct Outgoing {
    prefix: &'static str,
    now: i64,
    pages: HashMap<String, Sent>,
}

fn same_but_for(field: &str, value: &Value, was: &Value) -> bool {
    value.as_object().is_some_and(|fields| {
        fields
            .iter()
            .all(|(k, v)| k == field || was.get(k).unwrap_or(&Value::Null) == v)
    })
}

pub(super) fn hold_told_pages(
    cx: &CycleContext,
    (s, profile): (&BrowserState, &ProfileId),
    (prefix, title): (&'static str, &str),
    values: &mut IndexMap<String, Value>,
    base: &dyn Fn(&str) -> Option<Value>,
    may_be_old: &dyn Fn(&str) -> bool,
    now: i64,
) -> Outgoing {
    let page_of = |v: &Value| {
        let text = |field: &str| v.get(field).and_then(Value::as_str).unwrap_or_default();
        Page {
            url: text("u").to_owned(),
            title: text(title).to_owned(),
        }
    };
    let copies = sent_pages(s, profile, prefix);
    let mut pages = HashMap::new();
    let mut held = HeldPages::default();
    with_slot(cx, profile, prefix, |slot| {
        let told = &mut slot.pages;
        slot.titles_rest = false;
        told.retain(|key, _| values.contains_key(key));
        for (key, value) in values.iter_mut().filter(|(k, _)| k.starts_with(prefix)) {
            let copy = copies.get(key).map(|(copy, _)| copy.clone());
            let here = (copy.unwrap_or_default(), page_of(value));
            let Some(was) = base(key) else {
                pages.insert(key.clone(), here);
                continue;
            };
            let shared = page_of(&was);
            let tab = s.tabs.get(here.0.as_str());
            let grouped = in_folder(value);
            let changes_kind = prefix == PIN_TAB && grouped != in_folder(&was);
            let home_set = prefix == PIN_TAB && !grouped && here.1.url != shared.url;
            let next = Told::look(told.get_mut(key), &here, &shared, now);
            slot.titles_rest |= next == Next::Rests;
            match next {
                Next::Agreed => {
                    let agreed = Told::after(told.get(key), here, None);
                    told.insert(key.clone(), agreed);
                }
                Next::Held if !changes_kind && !home_set => {
                    value["u"] = Value::String(shared.url);
                    value[title] = Value::String(shared.title);
                }
                Next::Goes if !home_set && tab.is_some() && may_be_old(key) => {
                    held.0.extend(tab.map(|t| (here.0, t.url.clone())));
                    value["u"] = Value::String(shared.url);
                    value[title] = Value::String(shared.title);
                }
                Next::Rests if same_but_for(title, value, &was) => {
                    value[title] = Value::String(shared.title);
                }
                Next::Held | Next::Rests | Next::Goes => {
                    pages.insert(key.clone(), here);
                }
            }
        }
    });
    let slot = held_slot(prefix, profile);
    cx.memory
        .lock()
        .update(&slot, |before: &mut HeldPages| *before = held);
    Outgoing { prefix, now, pages }
}

fn sent_pages(s: &BrowserState, profile: &ProfileId, prefix: &str) -> HashMap<String, Sent> {
    let pins = prefix == PIN_TAB;
    let members = pinned_members(s);
    let home = pins.then(|| home_window(s, profile)).flatten();
    let mut pages = HashMap::new();
    for w in windows_home_first(s, home.as_ref()) {
        for t in w.tab_ids.iter().filter_map(|id| s.tabs.get(id)) {
            let pinned = t.pin.is_some() || members.contains(&t.id);
            if t.profile_id == *profile && pinned == pins {
                let key = format!("{prefix}{}", t.pin_key());
                pages.entry(key).or_insert_with(|| {
                    let (url, title) = (t.url.clone(), t.title.clone());
                    (t.id.to_string(), Page { url, title })
                });
            }
        }
    }
    pages
}

pub(super) fn forget_pages_sync_wrote(
    cx: &CycleContext,
    profile: &ProfileId,
    prefix: &str,
    wrote: Option<(BrowserState, BrowserState)>,
) {
    let Some((before, after)) = wrote else {
        return;
    };
    let before = sent_pages(&before, profile, prefix);
    let after = sent_pages(&after, profile, prefix);
    with_told(cx, profile, prefix, |told| {
        told.retain(|key, _| before.get(key) == after.get(key));
        let became_pins = after.iter().filter(|(key, _)| !before.contains_key(*key));
        for (key, sent) in became_pins.filter(|_| prefix == PIN_TAB) {
            told.insert(key.clone(), Told::after(None, sent.clone(), None));
        }
    });
}

impl Outgoing {
    pub(super) fn sent(mut self, cx: &CycleContext, profile: &ProfileId, keys: &HashSet<String>) {
        with_told(cx, profile, self.prefix, |told| {
            for key in keys {
                if let Some(page) = self.pages.remove(key) {
                    let next = Told::after(told.get(key), page, Some(self.now));
                    told.insert(key.clone(), next);
                }
            }
        });
    }
}

#[cfg(test)]
#[path = "told_pages_tests.rs"]
mod tests;
