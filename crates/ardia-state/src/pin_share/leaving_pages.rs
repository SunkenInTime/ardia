use std::collections::HashMap;

use super::*;
use crate::actions::same_address;
use crate::tabs::{is_blank_address, is_new_tab_url};

fn holds_own_page(tab: &Tab) -> bool {
    !is_blank_address(&tab.url) && !is_new_tab_url(&tab.url)
}

fn waits_blank_at_home(s: &BrowserState, copy: &Tab) -> bool {
    let home = copy.pinned_url.as_deref().unwrap_or_default();
    let window = s.windows.get(&copy.window_id);
    is_blank_address(copy.saved_url())
        && !is_blank_address(home)
        && !has_page(copy)
        && !is_frozen(copy)
        && window.is_some_and(|w| !crate::tab_use::shown_in(s, w).contains(&copy.id))
}

fn leads_back_to(copy: &Tab, page: &Tab) -> bool {
    let home = copy.pinned_url.as_deref();
    holds_own_page(copy) && home.is_some_and(|home| same_address(home, &page.url))
}

pub struct Leaving {
    pub state: BrowserState,
    pub left: Vec<Arc<Tab>>,
}

pub fn leave_shared_pages(s: &BrowserState, window: &WindowId) -> Leaving {
    let s = return_shared_pages(s, window);
    let mut next = s.clone();
    let mut left = Vec::new();
    let Some(closing) = s.windows.get(window).filter(|w| is_regular(Some(*w))) else {
        return Leaving { state: next, left };
    };
    let folder_tabs = crate::groups::pinned_group_members(&s.groups);
    let leaving: Vec<&Arc<Tab>> = closing
        .tab_ids
        .iter()
        .filter_map(|id| s.tabs.get(id))
        .filter(|page| holds_own_page(page))
        .filter(|page| page.is_pinned() || folder_tabs.contains(&page.id))
        .collect();
    let keys: HashSet<&str> = leaving.iter().map(|page| page.pin_key()).collect();
    let mut staying: HashMap<(&ProfileId, &str), Vec<&Arc<Tab>>> = HashMap::new();
    let mut pinned_elsewhere: HashSet<&ProfileId> = HashSet::new();
    for copy in s.tabs.values() {
        let same_pin = keys.contains(copy.pin_key());
        let pinned = copy.is_pinned() || folder_tabs.contains(&copy.id);
        if !(same_pin || pinned)
            || copy.window_id == *window
            || !is_regular(s.windows.get(&copy.window_id))
        {
            continue;
        }
        if pinned {
            pinned_elsewhere.insert(&copy.profile_id);
        }
        if same_pin {
            let pin = (&copy.profile_id, copy.pin_key());
            staying.entry(pin).or_default().push(copy);
        }
    }
    for page in leaving {
        let pin = (&page.profile_id, page.pin_key());
        let copies = staying.remove(&pin).unwrap_or_default();
        let mut stays = !pinned_elsewhere.contains(&page.profile_id);
        if copies.iter().any(|copy| holds_own_page(copy)) {
            stays |= copies.iter().any(|copy| leads_back_to(copy, page));
        } else {
            for copy in copies {
                if !waits_blank_at_home(&s, copy) {
                    continue;
                }
                let mut filled = (**copy).clone();
                take_shown_fields(&mut filled, page);
                filled.page.wake = Some(crate::model::restore_id(&page.history_key()));
                filled.page = asleep_from(&filled);
                Arc::make_mut(&mut next.tabs).insert(copy.id.clone(), Arc::new(filled));
                stays = true;
            }
        }
        if !stays {
            left.push(Arc::clone(page));
        }
    }
    Leaving { state: next, left }
}
