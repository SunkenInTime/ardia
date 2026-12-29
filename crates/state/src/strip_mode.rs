use crate::ids::{ProfileId, TabId};
use crate::json::Fields;
use crate::model::TabLayout;
use crate::settings::{AfterClosingTab, NewTabPosition, TabStripMode};
use crate::state::BrowserState;
use crate::tabs::Tab;
use std::collections::HashMap;

pub const RECENT_ROWS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StripDetour {
    pub tab: TabId,
    pub opener: TabId,
}

pub fn strip_mode_of(state: &BrowserState, window: &str) -> TabStripMode {
    if state.tab_layout(window) == TabLayout::Top {
        state.settings.tab_strip_mode
    } else {
        TabStripMode::Classic
    }
}

pub fn genius_strip(state: &BrowserState, window: &str) -> bool {
    strip_mode_of(state, window) == TabStripMode::Genius
}

pub fn even_strip(state: &BrowserState, window: &str) -> bool {
    strip_mode_of(state, window) != TabStripMode::Classic
}

pub fn new_tabs_beside_by_genius(state: &BrowserState, top: bool) -> bool {
    top && state.settings.tab_strip_mode == TabStripMode::Genius
        && !state.settings_meta.chosen_here("newTabPosition")
}

pub fn new_tab_position_in(state: &BrowserState, window: &str) -> NewTabPosition {
    if !genius_strip(state, window) || state.settings_meta.chosen_here("newTabPosition") {
        state.settings.new_tab_position
    } else {
        NewTabPosition::NextToCurrent
    }
}

pub fn returns_to_source(state: &BrowserState, window: &str) -> bool {
    genius_strip(state, window)
        && (state.settings.after_closing_tab == AfterClosingTab::PreviouslyActive
            || !state.settings_meta.chosen_here("afterClosingTab"))
}

pub fn keep_staged_tab_strip(fields: &mut Fields, saved: bool) {
    if saved && !fields.contains_key("tabStripMode") {
        fields.insert("tabStripMode".into(), "classic".into());
    }
}

fn plain_tabs<'a>(
    state: &'a BrowserState,
    window: &str,
    profile: Option<&ProfileId>,
) -> Vec<&'a std::sync::Arc<Tab>> {
    state
        .view_tabs(window, profile)
        .into_iter()
        .filter(|t| t.pin.is_none())
        .collect()
}

pub fn sleeps_now(tab: &Tab) -> bool {
    tab.page.is_asleep() || tab.live.discarded
}

pub fn sleepers_by_idle(state: &BrowserState, window: &str) -> Vec<TabId> {
    let mut sleepers: Vec<&std::sync::Arc<Tab>> = plain_tabs(state, window, None)
        .into_iter()
        .filter(|t| sleeps_now(t))
        .collect();
    sleepers.sort_by_key(|t| t.last_active_at);
    sleepers.into_iter().map(|t| t.id.clone()).collect()
}

pub fn playing_in(state: &BrowserState, window: &str) -> Vec<TabId> {
    plain_tabs(state, window, None)
        .into_iter()
        .filter(|t| t.live.audible)
        .map(|t| t.id.clone())
        .collect()
}

pub struct SiteTitle<'a> {
    pub id: &'a TabId,
    pub title: &'a str,
    pub site: &'a str,
}

fn is_separator(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|c| matches!(c, '-' | '–' | '—' | '|' | '·' | ':' | '•' | '»' | '/'))
}

fn same_word(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

fn trim_separators<'a>(words: &'a [&'a str]) -> &'a [&'a str] {
    let mut start = 0;
    let mut end = words.len();
    while start < end && is_separator(words[start]) {
        start += 1;
    }
    while end > start && is_separator(words[end - 1]) {
        end -= 1;
    }
    &words[start..end]
}

fn common_tail(lists: &[Vec<&str>]) -> usize {
    let mut n = 0;
    loop {
        let mut at = lists
            .iter()
            .map(|l| l.len().checked_sub(1 + n).map(|i| l[i]));
        let Some(Some(first)) = at.next() else {
            return n;
        };
        if !at.all(|w| w.is_some_and(|w| same_word(w, first))) {
            return n;
        }
        n += 1;
    }
}

fn shared_lead(a: &[&str], b: &[&str]) -> usize {
    a.iter()
        .zip(b.iter())
        .take_while(|(x, y)| same_word(x, y))
        .count()
}

const COLLISION_ROUNDS: usize = 3;

fn compare_words(a: &[&str], b: &[&str]) -> std::cmp::Ordering {
    for (x, y) in a.iter().zip(b.iter()) {
        let order = x
            .chars()
            .flat_map(char::to_lowercase)
            .cmp(y.chars().flat_map(char::to_lowercase));
        if order != std::cmp::Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

fn longest_leads(bodies: &[&[&str]]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..bodies.len()).collect();
    order.sort_by(|a, b| compare_words(bodies[*a], bodies[*b]));
    let mut runs: Vec<Vec<usize>> = Vec::new();
    for i in order {
        match runs.last_mut() {
            Some(run) if compare_words(bodies[run[0]], bodies[i]).is_eq() => run.push(i),
            _ => runs.push(vec![i]),
        }
    }
    let mut leads = vec![0; bodies.len()];
    for (r, run) in runs.iter().enumerate() {
        let body = bodies[run[0]];
        let before = r
            .checked_sub(1)
            .map_or(0, |p| shared_lead(body, bodies[runs[p][0]]));
        let after = runs
            .get(r + 1)
            .map_or(0, |next| shared_lead(body, bodies[next[0]]));
        for i in run {
            leads[*i] = before.max(after);
        }
    }
    leads
}

fn short_of(body: &[&str], lead: usize) -> String {
    let rest = if lead < body.len() {
        trim_separators(&body[lead..])
    } else {
        body
    };
    if rest.is_empty() { body } else { rest }.join(" ")
}

fn keep_distinct(bodies: &[&[&str]], leads: Vec<usize>) -> Vec<usize> {
    let mut out = leads;
    for round in 0..=COLLISION_ROUNDS {
        let mut by_short: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, body) in bodies.iter().enumerate() {
            by_short
                .entry(short_of(body, out[i]).to_lowercase())
                .or_default()
                .push(i);
        }
        let mut changed = false;
        for ids in by_short.values() {
            for i in ids {
                let others: Vec<usize> = ids
                    .iter()
                    .copied()
                    .filter(|j| !compare_words(bodies[*i], bodies[*j]).is_eq())
                    .collect();
                if others.is_empty() {
                    continue;
                }
                let lead = if round == COLLISION_ROUNDS {
                    0
                } else {
                    others
                        .iter()
                        .map(|j| shared_lead(bodies[*i], bodies[*j]))
                        .fold(out[*i], usize::min)
                };
                if lead != out[*i] {
                    out[*i] = lead;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    out
}

pub fn same_site_titles(tabs: &[SiteTitle]) -> HashMap<TabId, String> {
    let mut by_site: HashMap<&str, Vec<&SiteTitle>> = HashMap::new();
    let mut sites: Vec<&str> = Vec::new();
    for t in tabs.iter().filter(|t| !t.site.is_empty()) {
        let group = by_site.entry(t.site).or_default();
        if group.is_empty() {
            sites.push(t.site);
        }
        group.push(t);
    }
    let mut out = HashMap::new();
    for site in sites {
        let group = &by_site[site];
        if group.len() < 2 {
            continue;
        }
        let lists: Vec<Vec<&str>> = group
            .iter()
            .map(|t| t.title.split_whitespace().collect())
            .collect();
        let tail = common_tail(&lists);
        let bodies: Vec<&[&str]> = lists
            .iter()
            .map(|l| {
                if tail < l.len() {
                    trim_separators(&l[..l.len() - tail])
                } else {
                    &l[..]
                }
            })
            .collect();
        let leads = keep_distinct(&bodies, longest_leads(&bodies));
        for (i, body) in bodies.iter().enumerate() {
            let short = short_of(body, leads[i]);
            if !short.is_empty() && short != group[i].title.trim() {
                out.insert(group[i].id.clone(), short);
            }
        }
    }
    out
}

pub fn site_title_inputs(state: &BrowserState, window: &str) -> Vec<(TabId, String, String)> {
    plain_tabs(state, window, None)
        .into_iter()
        .filter(|t| t.custom_title.is_none())
        .map(|t| {
            (
                t.id.clone(),
                crate::omnibox::url::host_of(&t.url),
                t.display_title(),
            )
        })
        .collect()
}

pub fn short_titles_of(inputs: &[(TabId, String, String)]) -> HashMap<TabId, String> {
    let rows: Vec<SiteTitle> = inputs
        .iter()
        .map(|(id, site, title)| SiteTitle { id, title, site })
        .collect();
    same_site_titles(&rows)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListSection {
    Playing,
    Recent,
    All,
}

pub fn strip_list_sections(
    genius: bool,
    order: &[TabId],
    playing: &[TabId],
    last_active: impl Fn(&TabId) -> i64,
    active: Option<&TabId>,
) -> Vec<(ListSection, Vec<TabId>)> {
    let all = (ListSection::All, order.to_vec());
    if !genius {
        return vec![all];
    }
    let now_playing: Vec<TabId> = order
        .iter()
        .filter(|id| playing.contains(id))
        .cloned()
        .collect();
    let mut recent: Vec<TabId> = order
        .iter()
        .filter(|id| Some(*id) != active && !playing.contains(id))
        .cloned()
        .collect();
    recent.sort_by_key(|id| std::cmp::Reverse(last_active(id)));
    recent.truncate(RECENT_ROWS);
    let mut out = Vec::new();
    if !now_playing.is_empty() {
        out.push((ListSection::Playing, now_playing));
    }
    if !recent.is_empty() {
        out.push((ListSection::Recent, recent));
    }
    out.push(all);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(rows: &[(&str, &str, &str)]) -> HashMap<TabId, String> {
        let ids: Vec<TabId> = rows.iter().map(|(id, _, _)| TabId::new(*id)).collect();
        let list: Vec<SiteTitle> = rows
            .iter()
            .zip(ids.iter())
            .map(|((_, title, site), id)| SiteTitle { id, title, site })
            .collect();
        same_site_titles(&list)
    }

    fn get<'a>(m: &'a HashMap<TabId, String>, id: &str) -> Option<&'a str> {
        m.get(&TabId::new(id)).map(String::as_str)
    }

    #[test]
    fn same_site_tabs_drop_the_site_name_and_the_leading_words_they_share() {
        let t = titles(&[
            (
                "a",
                "javascript - How to debounce - Stack Overflow",
                "stackoverflow.com",
            ),
            (
                "b",
                "javascript - Promise.race timeout - Stack Overflow",
                "stackoverflow.com",
            ),
            ("c", "Inbox (3) - Gmail", "mail.google.com"),
            ("d", "Weather", "weather.com"),
        ]);
        assert_eq!(get(&t, "a"), Some("How to debounce"));
        assert_eq!(get(&t, "b"), Some("Promise.race timeout"));
        assert_eq!(get(&t, "c"), None);
        assert_eq!(get(&t, "d"), None);
    }

    #[test]
    fn identical_same_site_titles_stay_whole() {
        let t = titles(&[
            ("a", "GitHub", "github.com"),
            ("b", "GitHub", "github.com"),
            ("c", "Pull request #12 · ardia/ardia", "github.com"),
        ]);
        assert!(t.is_empty());
    }

    #[test]
    fn duplicate_titles_dont_stop_the_rest_of_a_site_from_trimming() {
        let t = titles(&[
            ("a", "javascript - How to debounce - Stack Overflow", "so"),
            ("b", "javascript - How to debounce - Stack Overflow", "so"),
            ("c", "javascript - Rust lifetimes - Stack Overflow", "so"),
        ]);
        assert_eq!(get(&t, "a"), Some("How to debounce"));
        assert_eq!(get(&t, "b"), Some("How to debounce"));
        assert_eq!(get(&t, "c"), Some("Rust lifetimes"));
    }

    #[test]
    fn trimming_never_leaves_two_different_same_site_titles_looking_the_same() {
        let t = titles(&[
            ("a", "Project Alpha Overview", "docs.example"),
            ("b", "Project Alpha Settings", "docs.example"),
            ("c", "Project Beta Overview", "docs.example"),
            ("d", "Project Beta Settings", "docs.example"),
        ]);
        let got: Vec<Option<&str>> = ["a", "b", "c", "d"].iter().map(|id| get(&t, id)).collect();
        assert_eq!(
            got,
            [
                Some("Alpha Overview"),
                Some("Alpha Settings"),
                Some("Beta Overview"),
                Some("Beta Settings")
            ]
        );
    }

    #[test]
    fn same_site_titles_for_hundreds_of_tabs_take_milliseconds() {
        let verbs = ["debounce", "throttle", "memoize"];
        let rows: Vec<(String, String)> = (0..400)
            .map(|i| {
                (
                    format!("t{i}"),
                    format!(
                        "javascript - How to {} a function call number {i} - Stack Overflow",
                        verbs[i % 3]
                    ),
                )
            })
            .collect();
        let ids: Vec<TabId> = rows.iter().map(|(id, _)| TabId::new(id)).collect();
        let list: Vec<SiteTitle> = rows
            .iter()
            .zip(ids.iter())
            .map(|((_, title), id)| SiteTitle {
                id,
                title,
                site: "stackoverflow.com",
            })
            .collect();
        let started = std::time::Instant::now();
        let t = same_site_titles(&list);
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_millis(500), "{took:?}");
        let distinct: std::collections::HashSet<&String> = t.values().collect();
        assert_eq!(distinct.len(), 400);
        assert_eq!(get(&t, "t7"), Some("7"));
    }

    #[test]
    fn simple_lists_strip_order_and_genius_starts_with_playing_then_recent() {
        let order: Vec<TabId> = "abcdefgh"
            .chars()
            .map(|c| TabId::new(c.to_string()))
            .collect();
        let used = |id: &TabId| match id.as_str() {
            "a" => 1,
            "b" => 9,
            "c" => 3,
            "d" => 8,
            "e" => 2,
            "f" => 7,
            "g" => 6,
            _ => 5,
        };
        let id = |s: &str| TabId::new(s);
        assert_eq!(
            strip_list_sections(false, &order, &[id("c")], used, Some(&id("a"))),
            vec![(ListSection::All, order.clone())]
        );
        let genius = strip_list_sections(true, &order, &[id("g"), id("c")], used, Some(&id("b")));
        let kinds: Vec<ListSection> = genius.iter().map(|(k, _)| *k).collect();
        assert_eq!(
            kinds,
            vec![ListSection::Playing, ListSection::Recent, ListSection::All]
        );
        assert_eq!(genius[0].1, vec![id("c"), id("g")]);
        assert_eq!(
            genius[1].1,
            vec![id("d"), id("f"), id("h"), id("e"), id("a")]
        );
        assert_eq!(genius[2].1, order);
    }

    #[test]
    fn an_install_from_before_the_modes_keeps_the_staged_fit() {
        let mut saved = Fields::new();
        saved.insert("tabLayout".into(), "top".into());
        keep_staged_tab_strip(&mut saved, true);
        assert_eq!(saved.get("tabStripMode"), Some(&"classic".into()));
        let mut chosen = Fields::new();
        chosen.insert("tabStripMode".into(), "genius".into());
        keep_staged_tab_strip(&mut chosen, true);
        assert_eq!(chosen.get("tabStripMode"), Some(&"genius".into()));
        let mut fresh = Fields::new();
        keep_staged_tab_strip(&mut fresh, false);
        assert!(fresh.is_empty());
        assert_eq!(
            crate::settings::Settings::default().tab_strip_mode,
            TabStripMode::Simple
        );
    }
}
