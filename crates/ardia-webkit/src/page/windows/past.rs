use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ardia_state::TabId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{Page, PageSpec, bridge, page_of};
use crate::page::OpeningHistory;

const MOST_PAGES: usize = 50;
const MOST_FILES: usize = 400;
const FOLDER: &str = "Tab History";

thread_local! {
    static KEPT_IN: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static HANDED_ON: RefCell<HashMap<TabId, Saved>> = RefCell::default();
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    profile: String,
    pages: Vec<String>,
    shown: usize,
}

#[derive(Debug, Default)]
pub(super) struct Past {
    earlier: Vec<String>,
    later: Vec<String>,
    listed: Vec<String>,
    shown: usize,
    newest: Option<i64>,
    jumping: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Listed {
    pages: Vec<String>,
    shown: usize,
    newest: Option<i64>,
}

fn listed_in(history: &Value) -> Option<Listed> {
    let shown = usize::try_from(history.get("currentIndex")?.as_i64()?).ok()?;
    let entries = history.get("entries")?.as_array()?;
    let pages = entries
        .iter()
        .map(|entry| Some(entry.get("url")?.as_str()?.to_owned()))
        .collect::<Option<Vec<_>>>()?;
    (shown < pages.len()).then_some(Listed {
        newest: entries.last().and_then(|entry| entry.get("id")?.as_i64()),
        pages,
        shown,
    })
}

impl Past {
    fn restored(saved: &Saved, url: &str) -> Option<Self> {
        if saved.pages.get(saved.shown).map(String::as_str) != Some(url) {
            return None;
        }
        Some(Self {
            earlier: saved.pages[..saved.shown].to_vec(),
            later: saved.pages[saved.shown + 1..].to_vec(),
            ..Self::default()
        })
    }

    fn note(&mut self, listed: Listed) {
        let went_somewhere_new = self.newest.is_some() && listed.newest != self.newest;
        if went_somewhere_new && !self.jumping {
            self.later.clear();
        }
        self.newest = listed.newest;
        self.listed = listed.pages;
        self.shown = listed.shown;
    }

    pub(super) fn before(&self) -> Vec<String> {
        let here = self.listed.iter().take(self.shown);
        self.earlier.iter().chain(here).cloned().collect()
    }

    fn all(&self) -> (Vec<String>, usize) {
        let pages: Vec<String> = [&self.earlier, &self.listed, &self.later]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        (pages, self.earlier.len() + self.shown)
    }

    fn saved(&self, profile: &str) -> Option<Saved> {
        let (pages, shown) = self.all();
        if pages.len() < 2 {
            return None;
        }
        let start = shown.saturating_sub(MOST_PAGES / 2);
        let end = pages.len().min(start + MOST_PAGES);
        Some(Saved {
            profile: profile.to_owned(),
            pages: pages[start..end].to_vec(),
            shown: shown - start,
        })
    }

    fn step_back(&mut self) -> Option<String> {
        let to = self.earlier.pop()?;
        let after = self.listed.split_off(self.shown.min(self.listed.len()));
        self.later.splice(0..0, after);
        self.jump_from_here();
        Some(to)
    }

    fn step_forward(&mut self) -> Option<String> {
        if self.later.is_empty() {
            return None;
        }
        let to = self.later.remove(0);
        self.listed.truncate(self.shown + 1);
        self.earlier.append(&mut self.listed);
        self.jump_from_here();
        Some(to)
    }

    fn jump_from_here(&mut self) {
        self.listed.clear();
        self.shown = 0;
        self.jumping = true;
    }

    pub(super) fn has_earlier(&self) -> bool {
        !self.earlier.is_empty()
    }

    pub(super) fn has_later(&self) -> bool {
        !self.later.is_empty()
    }
}

pub(super) fn keep_in(webview_folder: Option<&Path>) {
    let folder = webview_folder.map(|folder| folder.join(FOLDER));
    KEPT_IN.with_borrow_mut(|kept| kept.clone_from(&folder));
    if let Some(folder) = folder {
        super::jobs::off_the_main_thread("edge-tab-history", move || prune(&folder), |_| {});
    }
}

fn prune(folder: &Path) {
    let Ok(files) = std::fs::read_dir(folder) else {
        return;
    };
    let mut files: Vec<_> = files
        .flatten()
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    files.sort_by_key(|(written, _)| std::cmp::Reverse(*written));
    for (_, old) in files.into_iter().skip(MOST_FILES) {
        let _ = std::fs::remove_file(old);
    }
}

fn file_of(tab: &TabId) -> Option<PathBuf> {
    let name: String = Sha256::digest(tab.as_str().as_bytes())
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    KEPT_IN.with_borrow(|kept| Some(kept.as_ref()?.join(format!("{name}.json"))))
}

fn read(tab: &TabId, profile: &str) -> Option<Saved> {
    HANDED_ON
        .with_borrow_mut(|handed| handed.remove(tab))
        .or_else(|| serde_json::from_slice(&std::fs::read(file_of(tab)?).ok()?).ok())
        .filter(|saved| saved.profile == profile && saved.shown < saved.pages.len())
}

fn write(tab: &TabId, saved: Option<&Saved>) {
    let Some(path) = file_of(tab) else {
        return;
    };
    let bytes = saved.and_then(|saved| serde_json::to_vec(saved).ok());
    super::jobs::off_the_main_thread(
        "edge-tab-history",
        move || {
            let Some(bytes) = bytes else {
                let _ = std::fs::remove_file(&path);
                return;
            };
            let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
            let fresh = path.with_extension("new");
            let written = std::fs::create_dir_all(folder)
                .and_then(|()| std::fs::write(&fresh, bytes))
                .and_then(|()| std::fs::rename(&fresh, &path));
            if let Err(problem) = written {
                log::debug!("a tab's earlier pages weren't saved: {problem}");
            }
        },
        |_| {},
    );
}

pub(super) fn copy(to: &TabId, from: &TabId, profile: &str) {
    let live = page_of(from).and_then(|page| page.past.borrow().saved(profile));
    let Some(saved) = live.or_else(|| read(from, profile)) else {
        return;
    };
    write(to, Some(&saved));
    if let Some(page) = page_of(to) {
        let url = saved.pages[saved.shown].clone();
        if let Some(past) = Past::restored(&saved, &url) {
            *page.past.borrow_mut() = past;
            page.queue_navigation();
        }
    } else {
        HANDED_ON.with_borrow_mut(|handed| handed.insert(to.clone(), saved));
    }
}

pub(super) fn forget_all(profile: &str) {
    let pages: Vec<Rc<Page>> = super::PAGES.with_borrow(|pages| pages.values().cloned().collect());
    for page in pages.iter().filter(|page| page.profile == profile) {
        {
            let mut past = page.past.borrow_mut();
            past.earlier.clear();
            past.later.clear();
        }
        page.queue_navigation();
    }
    HANDED_ON.with_borrow_mut(|handed| handed.retain(|_, saved| saved.profile != profile));
    let Some(folder) = KEPT_IN.with_borrow(Clone::clone) else {
        return;
    };
    let profile = profile.to_owned();
    super::jobs::off_the_main_thread(
        "edge-tab-history",
        move || {
            for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let owned = std::fs::read(file.path())
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
                    .is_none_or(|saved| saved.profile == profile);
                if owned {
                    let _ = std::fs::remove_file(file.path());
                }
            }
        },
        |_| {},
    );
}

impl Page {
    pub(super) fn restore_past(&self, spec: &PageSpec) {
        if spec.private || spec.history != OpeningHistory::Saved {
            return;
        }
        if let Some(past) = read(&spec.tab, &spec.profile)
            .as_ref()
            .and_then(|saved| Past::restored(saved, &spec.url))
        {
            *self.past.borrow_mut() = past;
        }
    }

    pub(super) fn read_past(self: &Rc<Self>) {
        let Some(live) = self.live() else {
            return;
        };
        let me = Rc::downgrade(self);
        bridge::ask(
            &live.web,
            None,
            "Page.getNavigationHistory",
            &serde_json::json!({}),
            move |history| {
                let Some(page) = me.upgrade().filter(|page| !page.closed.get()) else {
                    return;
                };
                let Some(listed) = history.as_ref().and_then(listed_in) else {
                    return;
                };
                page.past.borrow_mut().note(listed);
                page.save_past();
                page.queue_navigation();
            },
        );
    }

    fn save_past(&self) {
        let past = self.past.borrow();
        if self.private || past.jumping {
            return;
        }
        if let Some(tab) = self.tab.borrow().as_ref() {
            write(tab, past.saved(&self.profile).as_ref());
        }
    }

    pub(super) fn step(self: &Rc<Self>, back: bool) -> bool {
        let to = {
            let mut past = self.past.borrow_mut();
            if back {
                past.step_back()
            } else {
                past.step_forward()
            }
        };
        let Some(url) = to else {
            return false;
        };
        self.navigate(&url);
        true
    }

    pub(super) fn arrived(self: &Rc<Self>) {
        if !std::mem::take(&mut self.past.borrow_mut().jumping) {
            return;
        }
        let Some(live) = self.live() else {
            return;
        };
        let me = Rc::downgrade(self);
        bridge::ask(
            &live.web,
            None,
            "Page.resetNavigationHistory",
            &serde_json::json!({}),
            move |_| {
                if let Some(page) = me.upgrade().filter(|page| !page.closed.get()) {
                    page.past.borrow_mut().newest = None;
                    page.read_past();
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn listed(pages: &[&str], shown: usize, newest: i64) -> Listed {
        Listed {
            pages: pages.iter().map(|page| (*page).to_owned()).collect(),
            shown,
            newest: Some(newest),
        }
    }

    fn walk(past: &Past) -> (Vec<String>, usize) {
        past.all()
    }

    fn reopened(pages: &[&str], shown: usize) -> Past {
        let saved = Saved {
            profile: "Default".into(),
            pages: pages.iter().map(|page| (*page).to_owned()).collect(),
            shown,
        };
        let mut past = Past::restored(&saved, pages[shown]).unwrap();
        past.note(listed(&[pages[shown]], 0, 1));
        past
    }

    fn land(past: &mut Past, url: &str, newest: i64) {
        assert!(past.jumping);
        past.jumping = false;
        past.newest = None;
        past.note(listed(&[url], 0, newest));
    }

    #[test]
    fn a_reopened_tab_walks_back_and_forward_through_every_page_it_had() {
        let mut past = reopened(&["a", "b", "c", "d"], 2);
        assert_eq!(past.before(), ["a", "b"]);
        assert_eq!(past.step_back().as_deref(), Some("b"));
        land(&mut past, "b", 2);
        assert_eq!(past.step_back().as_deref(), Some("a"));
        land(&mut past, "a", 3);
        assert_eq!(past.step_back(), None);
        for (at, to) in ["b", "c", "d"].into_iter().enumerate() {
            assert_eq!(past.step_forward().as_deref(), Some(to));
            land(&mut past, to, 4 + at as i64);
            assert_eq!(walk(&past).0, ["a", "b", "c", "d"]);
            assert_eq!(walk(&past).1, at + 1);
        }
        assert_eq!(past.step_forward(), None);
    }

    #[test]
    fn following_a_link_drops_the_pages_ahead_and_keeps_the_ones_behind() {
        let mut past = reopened(&["a", "b", "c"], 1);
        assert!(past.has_later());
        past.note(listed(&["b", "x"], 1, 2));
        assert!(!past.has_later());
        assert_eq!(walk(&past), (vec!["a".into(), "b".into(), "x".into()], 2));
        assert_eq!(past.before(), ["a", "b"]);
    }

    #[test]
    fn a_saved_list_is_bounded_around_the_shown_page_and_only_kept_when_there_is_one() {
        let mut past = Past::default();
        past.note(listed(&["only"], 0, 1));
        assert_eq!(past.saved("Default"), None);
        let many: Vec<String> = (0..200).map(|page| page.to_string()).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        past.note(listed(&many, 150, 200));
        let saved = past.saved("Default").unwrap();
        assert_eq!(saved.pages.len(), MOST_PAGES);
        assert_eq!(saved.pages[saved.shown], "150");
        assert!(Past::restored(&saved, "151").is_none(), "another page");
    }

    #[test]
    fn the_engines_answer_lists_every_page_and_the_shown_one() {
        let entries = json!([
            { "id": 4, "url": "https://a.test/" },
            { "id": 9, "url": "https://b.test/" },
        ]);
        let read = listed_in(&json!({ "currentIndex": 1, "entries": entries })).unwrap();
        assert_eq!(read, listed(&["https://a.test/", "https://b.test/"], 1, 9));
        assert_eq!(
            listed_in(&json!({ "currentIndex": 2, "entries": entries })),
            None
        );
        assert_eq!(listed_in(&json!({ "currentIndex": -1 })), None);
    }
}
