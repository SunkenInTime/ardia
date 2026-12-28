use std::collections::HashSet;

use ardia_state::actions::address_form;
use ardia_state::tabs::Tab;
use ardia_state::{BrowserState, ProfileId};
use sha2::{Digest, Sha256};

pub(super) struct SharedKeys {
    held: HashSet<String>,
}

impl SharedKeys {
    pub(super) fn beside(s: &BrowserState, profile: &ProfileId) -> Self {
        let here = s.tabs.values().filter(|t| t.profile_id == *profile);
        let held = here.map(|t| t.pin_key().to_owned());
        Self {
            held: held.collect(),
        }
    }

    pub(super) fn for_page(&self, tab: &Tab) -> String {
        let mut keys = (0..).map(|n| key_of(tab.pin_key(), &tab.url, n));
        let free = keys.find(|key| !self.held.contains(key));
        free.expect("keys never run out")
    }
}

fn key_of(was: &str, url: &str, n: u32) -> String {
    let (is_app, path, query, fragment) = address_form(url);
    let page = format!("{is_app}\u{1}{path}\u{1}{query}\u{1}{fragment}");
    let hash = Sha256::digest(format!("{was}\u{1}{page}\u{1}{n}"));
    let hash = hash[..16].iter().map(|byte| format!("{byte:02x}"));
    format!("tab-{}", hash.collect::<String>())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ardia_state::TabId;
    use ardia_state::actions::same_address;

    use super::*;
    use crate::rebase_tests::default_profile;
    use crate::tests::{mac, open_win};

    #[test]
    fn two_addresses_give_one_key_exactly_if_they_count_as_the_same() {
        let mut urls = vec![String::new(), "ardia://newtab/".to_owned()];
        for scheme in ["https://", "http://"] {
            for host in ["page.example", "www.page.example"] {
                for path in ["", "/", "/a", "/a/", "/a//", "/b"] {
                    for rest in ["", "?q=1", "?q=2", "#", "#part", "#/part", "?q=1#part"] {
                        urls.push(format!("{scheme}{host}{path}{rest}"));
                    }
                }
            }
        }
        for a in &urls {
            for b in &urls {
                let is_one = key_of("tab-1", a, 0) == key_of("tab-1", b, 0);
                assert_eq!(is_one, same_address(a, b), "{a} and {b}");
            }
        }
    }

    #[test]
    fn a_key_another_tab_holds_is_never_given_again_whatever_page_that_tab_shows() {
        const PAGE: &str = "https://page.example/";
        let m = mac("pc-keys");
        for url in [PAGE, "https://other.example/"] {
            open_win(&m.store, &default_profile(), Some(url));
        }
        let s = (*m.store.snapshot()).clone();
        let tab = s.tabs.values().find(|t| t.url == PAGE).unwrap().clone();
        let first = SharedKeys::beside(&s, &default_profile()).for_page(&tab);
        assert_eq!(first, key_of(tab.pin_key(), PAGE, 0));
        for page in [PAGE, "https://other.example/"] {
            let mut s = s.clone();
            let mut holds = Vec::new();
            for n in 0..2 {
                let mut holder = (*tab).clone();
                holder.id = TabId::new(format!("holder-{n}"));
                holder.url = page.to_owned();
                holder.pin_key = Some(key_of(tab.pin_key(), PAGE, n));
                holds.extend(holder.pin_key.clone());
                Arc::make_mut(&mut s.tabs).insert(holder.id.clone(), Arc::new(holder));
                let next = SharedKeys::beside(&s, &default_profile()).for_page(&tab);
                assert_eq!(next, key_of(tab.pin_key(), PAGE, n + 1), "{page}");
                assert!(!holds.contains(&next), "{page}");
            }
        }
    }
}
