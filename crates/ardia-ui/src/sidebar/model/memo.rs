use std::rc::Rc;
use std::sync::Arc;

use ardia_state::tabs::Tab;
use ardia_state::windows::BrowserWindow;
use ardia_state::{BrowserState, ProfileId, TabId};

use super::{Entry, Sections, build_sections};

struct SectionsMemo {
    window: Arc<BrowserWindow>,
    tabs: Arc<ardia_state::state::TabMap>,
    groups: Arc<ardia_state::groups::Groups>,
    splits: Arc<ardia_state::state::SplitMap>,
    hides_empty_cards: bool,
    sections: Rc<Sections>,
}

const MEMO_LIMIT: usize = 16;
const FEW_CHANGED: usize = 8;

crate::window::forget::window_state! {
    static SECTIONS: Vec<SectionsMemo> where |m: &SectionsMemo, key: &str| m.window.id.as_str() == key;
}

thread_local! {
    static GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub fn sections_built() -> u64 {
    GENERATION.with(std::cell::Cell::get)
}

pub fn sections_for(state: &BrowserState, window: &str, profile: Option<&ProfileId>) -> Sections {
    (*shared_sections_for(state, window, profile)).clone()
}

pub fn shared_sections(state: &BrowserState, window: &str) -> Rc<Sections> {
    shared_sections_for(state, window, None)
}

pub fn shared_sections_for(
    state: &BrowserState,
    window: &str,
    profile: Option<&ProfileId>,
) -> Rc<Sections> {
    let Some(view) = state.window(window) else {
        return Rc::new(Sections {
            profile: profile.cloned(),
            ..Sections::default()
        });
    };
    let shows = profile.unwrap_or(&view.profile_id);
    SECTIONS.with_borrow_mut(|memo| {
        if let Some(index) = memo
            .iter()
            .rposition(|m| m.window.id == view.id && m.sections.profile.as_ref() == Some(shows))
        {
            let mut previous = memo.remove(index);
            if previous.keeps(view, shows, state) {
                previous.window = Arc::clone(view);
                let sections = Rc::clone(&previous.sections);
                memo.push(previous);
                return sections;
            }
        }
        let generation = next_generation();
        let sections = Rc::new(Sections {
            generation,
            structural_generation: generation,
            profile: Some(shows.clone()),
            ..build_sections(state, window, Some(shows))
        });
        push_bounded(
            memo,
            SectionsMemo {
                window: Arc::clone(view),
                tabs: Arc::clone(&state.tabs),
                groups: Arc::clone(&state.groups),
                splits: Arc::clone(&state.splits),
                hides_empty_cards: state.new_tab_opens_bar(),
                sections: Rc::clone(&sections),
            },
        );
        sections
    })
}

fn push_bounded(memo: &mut Vec<SectionsMemo>, entry: SectionsMemo) {
    if memo.len() >= MEMO_LIMIT {
        memo.remove(0);
    }
    memo.push(entry);
}

fn next_generation() -> u64 {
    GENERATION.with(|g| {
        g.set(g.get() + 1);
        g.get()
    })
}

impl SectionsMemo {
    fn keeps(
        &mut self,
        view: &Arc<BrowserWindow>,
        shows: &ProfileId,
        state: &BrowserState,
    ) -> bool {
        let same_rows = Arc::ptr_eq(&self.window, view)
            || crate::window::active_switch::sections_keep_across(&self.window, view, state);
        same_rows
            && Arc::ptr_eq(&self.groups, &state.groups)
            && Arc::ptr_eq(&self.splits, &state.splits)
            && self.hides_empty_cards == state.new_tab_opens_bar()
            && self.refresh_tabs(state, shows)
    }

    fn refresh_tabs(&mut self, state: &BrowserState, shows: &ProfileId) -> bool {
        if Arc::ptr_eq(&self.tabs, &state.tabs) {
            return true;
        }
        let mut changed = false;
        let mut restamped = false;
        let mut changed_ids = state.tabs.changed_ids(&self.tabs);
        let moved = refresh_ids(&self.window.tab_ids, &mut changed_ids);
        for id in moved {
            let (Some(old), Some(new)) = (self.tabs.get(id), state.tabs.get(id)) else {
                return false;
            };
            if Arc::ptr_eq(old, new) {
                continue;
            }
            if old.profile_id != new.profile_id || old.pin != new.pin {
                return false;
            }
            if &new.profile_id == shows {
                if new.live.peek != old.live.peek
                    || state.hidden_empty_card(new) != state.hidden_empty_card(old)
                    || new.live_item.is_some() != old.live_item.is_some()
                {
                    return false;
                }
                if only_restamped(old, new) {
                    restamped = true;
                } else {
                    changed = true;
                }
            }
        }
        if changed || restamped {
            let sections = Rc::make_mut(&mut self.sections);
            if changed {
                sections.generation = next_generation();
            }
            for tab in &mut sections.tiles {
                refresh_tab(state, moved, tab);
            }
            refresh_entries(state, moved, &mut sections.pinned);
            refresh_entries(state, moved, &mut sections.unpinned);
        }
        self.tabs = Arc::clone(&state.tabs);
        true
    }
}

fn refresh_ids<'a>(own: &'a [TabId], changed: &'a mut Vec<TabId>) -> &'a [TabId] {
    if changed.len() > FEW_CHANGED {
        return own;
    }
    changed.retain(|id| own.contains(id));
    changed
}

fn only_restamped(old: &Tab, new: &Tab) -> bool {
    old.last_active_at != new.last_active_at && new.eq_ignoring_last_active(old)
}

fn refresh_tab(state: &BrowserState, moved: &[TabId], tab: &mut Arc<Tab>) {
    if moved.len() <= FEW_CHANGED && !moved.contains(&tab.id) {
        return;
    }
    if let Some(next) = state.tabs.get(&tab.id)
        && !Arc::ptr_eq(tab, next)
    {
        *tab = Arc::clone(next);
    }
}

fn refresh_entries(state: &BrowserState, moved: &[TabId], entries: &mut [Entry]) {
    for entry in entries {
        match entry {
            Entry::Tab { tab, .. } => refresh_tab(state, moved, tab),
            Entry::Split { tabs, .. } => {
                for tab in tabs {
                    refresh_tab(state, moved, tab);
                }
            }
            Entry::Group { children, .. } => refresh_entries(state, moved, children),
        }
    }
}

#[cfg(test)]
mod tests {
    use ardia_state::actions::{Action, NewTab, PageUpdate};
    use ardia_state::model::TabPin;
    use ardia_state::windows::WindowKind;
    use ardia_state::{BrowserStore, IdGen};

    use super::*;

    const KINDS: usize = 16;

    #[test]
    fn small_changes_filter_in_place_and_large_batches_borrow_the_window() {
        let own: Vec<_> = (0..20).map(|i| TabId::new(format!("tab-{i}"))).collect();
        for count in 0..=own.len() {
            let mut changed = own[..count].to_vec();
            if let Some(first) = changed.first_mut() {
                *first = TabId::new("elsewhere");
            }
            let original = changed.as_ptr();
            let ids = refresh_ids(&own, &mut changed);
            if count <= FEW_CHANGED {
                assert_eq!(ids, &own[count.min(1)..count]);
                assert_eq!(ids.as_ptr(), original);
            } else {
                assert!(std::ptr::eq(ids, own.as_slice()));
            }
        }
    }

    fn change(state: &BrowserState, kind: usize, step: usize) -> Option<Action> {
        let window = state.windows.get_index(step % state.windows.len())?.1;
        let other = state.windows.get_index((step + 1) % state.windows.len())?.1;
        let tab = window
            .tab_ids
            .get(step % window.tab_ids.len().max(1))?
            .clone();
        let page = |update| Action::UpdatePage {
            tab: tab.clone(),
            update,
        };
        let blank = PageUpdate::default;
        let profile = state.profile_order[step % state.profile_order.len()].clone();
        let id = window.id.clone();
        Some(match kind {
            0 => page(PageUpdate {
                title: Some(format!("Title {step}")),
                ..blank()
            }),
            1 => page(PageUpdate {
                favicon: Some(Some(format!("https://i{step}.test/"))),
                ..blank()
            }),
            2 => page(PageUpdate {
                loading: Some(step.is_multiple_of(2)),
                ..blank()
            }),
            3 => page(PageUpdate {
                audible: Some(step.is_multiple_of(2)),
                ..blank()
            }),
            4 => page(PageUpdate {
                url: Some(format!("https://moved{step}.test/")),
                ..blank()
            }),
            5 => Action::ActivateTab { tab },
            6 => Action::NewTab {
                window: id,
                tab: NewTab {
                    url: Some(format!("https://n{step}.test/")),
                    ..NewTab::default()
                },
            },
            7 => Action::CloseTabs {
                tabs: vec![tab],
                last_closes_window: false,
            },
            8 => Action::MoveTab {
                tab,
                window: id,
                index: 0,
            },
            9 => Action::MoveTab {
                tab,
                window: other.id.clone(),
                index: 1,
            },
            10 => Action::SetPin {
                tab,
                pin: Some(TabPin::Row),
            },
            11 => Action::SetPin { tab, pin: None },
            12 => Action::MoveTabsToProfile {
                tabs: vec![tab],
                profile,
                before: None,
                background: true,
            },
            13 => Action::SwitchProfile {
                window: id,
                profile,
            },
            14 => Action::SleepTabs {
                tabs: window.tab_ids.clone(),
            },
            _ => Action::GroupTabs {
                tabs: vec![tab],
                name: format!("G{step}"),
                pinned: false,
            },
        })
    }

    fn rows(sections: &Sections) -> String {
        format!(
            "{:?}",
            (&sections.tiles, &sections.pinned, &sections.unpinned)
        )
    }

    fn step(store: &BrowserStore, kind: usize, at: usize) {
        let before = store.snapshot();
        let Some(action) = change(&before, kind, at) else {
            return;
        };
        let was: Vec<_> = before
            .windows
            .keys()
            .map(|id| shared_sections(&before, id.as_str()))
            .collect();
        let _ = store.dispatch(action);
        let after = store.snapshot();
        for (window, was) in after.windows.keys().zip(was) {
            for profile in after.profile_order.iter() {
                let kept = shared_sections_for(&after, window.as_str(), Some(profile));
                let fresh = build_sections(&after, window.as_str(), Some(profile));
                assert_eq!(rows(&kept), rows(&fresh), "kind {kind} at {at}");
            }
            let now = shared_sections(&after, window.as_str());
            let stamped = |s: &Sections| {
                let ids = s.ordered_tabs();
                let tab = |id: &TabId, from: &BrowserState| from.tab(id.as_str()).cloned();
                let state = if std::ptr::eq(s, &*was) {
                    &before
                } else {
                    &after
                };
                ids.iter().map(|id| tab(id, state)).collect::<Vec<_>>()
            };
            let (old, new) = (stamped(&was), stamped(&now));
            let same = old.len() == new.len()
                && old.iter().zip(&new).all(|pair| match pair {
                    (Some(a), Some(b)) => a.eq_ignoring_last_active(b),
                    _ => false,
                });
            assert!(
                same || was.generation != now.generation,
                "kind {kind} at {at}"
            );
        }
        let details = before.tabs.len() == after.tabs.len()
            && after.tabs.iter().all(|(id, next)| {
                before.tabs.get(id).is_some_and(|was| {
                    Arc::ptr_eq(was, next) || was.differs_only_in_page_details(next)
                })
            });
        assert_eq!(before.tabs_differ_only_in_page_details(&after), details);
    }

    fn two_windows(tabs: usize) -> BrowserState {
        let ids = IdGen::with_launch("memo");
        let store = BrowserStore::in_memory(BrowserState::default(), ids);
        let open = |_| Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        };
        store.dispatch_batch((0..2).map(open).collect()).unwrap();
        let work = Action::CreateProfile {
            name: "Work".into(),
            color: None,
            icon: None,
        };
        store.dispatch(work).unwrap();
        for at in 0..tabs {
            store
                .dispatch(change(&store.snapshot(), 6, at).unwrap())
                .unwrap();
        }
        BrowserState::clone(&store.snapshot())
    }

    fn store_of(state: &BrowserState) -> BrowserStore {
        BrowserStore::in_memory(state.clone(), IdGen::with_launch("run"))
    }

    #[test]
    fn kept_sections_match_a_full_rebuild_after_every_short_sequence() {
        let start = two_windows(4);
        for code in 0..KINDS.pow(3) {
            let store = store_of(&start);
            for (at, kind) in [code, code / KINDS, code / KINDS / KINDS]
                .into_iter()
                .enumerate()
            {
                step(&store, kind % KINDS, at + code % 3);
            }
        }
    }

    #[test]
    fn kept_sections_match_a_full_rebuild_through_long_random_runs() {
        let start = two_windows(40);
        for seed in 1..=8u64 {
            let store = store_of(&start);
            let mut roll = seed;
            for _ in 0..150 {
                roll = roll.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                step(
                    &store,
                    (roll >> 33) as usize % KINDS,
                    (roll >> 40) as usize % 97,
                );
            }
        }
    }
}
