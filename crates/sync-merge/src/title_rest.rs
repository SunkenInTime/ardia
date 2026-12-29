use crate::Millis;
use serde_json::Value;
use std::collections::HashMap;

pub const TITLE_REST_MS: Millis = 10 * 60_000;

type Page = (String, usize);

#[derive(Clone, Debug, Default)]
pub struct TitleRest {
    titled_at: HashMap<Page, Millis>,
    waits: bool,
}

fn tabs_of(list: &Value) -> Vec<(Page, Option<&Value>)> {
    let mut copies: HashMap<&str, usize> = HashMap::new();
    let tabs = list.get("tabs").and_then(Value::as_array);
    tabs.into_iter()
        .flatten()
        .map(|tab| {
            let url = tab.get("u").and_then(Value::as_str).unwrap_or_default();
            let copy = copies.entry(url).or_default();
            *copy += 1;
            ((url.to_owned(), *copy), tab.get("t"))
        })
        .collect()
}

fn new_titles(list: &Value, told: &Value) -> Option<Vec<Page>> {
    let (tabs, told_tabs) = (tabs_of(list), tabs_of(told));
    let pages = |tabs: &[(Page, Option<&Value>)]| -> Vec<Page> {
        tabs.iter().map(|(page, _)| page.clone()).collect()
    };
    if list.get("n") != told.get("n") || pages(&tabs) != pages(&told_tabs) {
        return None;
    }
    let titles = tabs.into_iter().zip(told_tabs);
    let changed = titles.filter(|((_, title), (_, told_title))| title != told_title);
    Some(changed.map(|((page, _), _)| page).collect())
}

impl TitleRest {
    pub fn waits(&self) -> bool {
        self.waits
    }

    pub fn hold(&mut self, list: &mut Value, told: Option<&Value>, now: Millis) -> Vec<Page> {
        let open = tabs_of(list);
        self.titled_at
            .retain(|page, _| open.iter().any(|(here, _)| here == page));
        self.waits = false;
        let Some((told, titles)) = told.and_then(|told| Some((told, new_titles(list, told)?)))
        else {
            return Vec::new();
        };
        let rests = |page: &Page| {
            let at = self.titled_at.get(page).copied();
            at.is_some_and(|at| (at..at.saturating_add(TITLE_REST_MS)).contains(&now))
        };
        if !titles.is_empty() && titles.iter().all(rests) {
            self.waits = true;
            list.clone_from(told);
        }
        titles
    }

    pub fn sent(&mut self, titles: Vec<Page>, now: Millis) {
        self.titled_at
            .extend(titles.into_iter().map(|page| (page, now)));
    }
}

#[cfg(test)]
#[path = "title_rest_tests.rs"]
mod tests;
