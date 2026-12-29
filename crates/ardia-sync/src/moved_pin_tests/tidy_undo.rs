use std::collections::BTreeSet;
use std::sync::Arc;

use ardia_state::actions::{Action, NewTab};
use ardia_state::model::{TabPage, TabPin};
use ardia_state::tidy::{Tidied, TidyScope, can_undo_tidy, tidied_in, tidy_plan_in};
use ardia_state::{TabId, WindowId};

use super::edit;
use crate::rebase_tests::default_profile;
use crate::tests::{Mac, mac, open_win, pstr, tmp};

pub(super) const MINE: &str = "https://site.example/mine";
pub(super) const OTHER: &str = "https://site.example/other";
pub(super) const START: &str = "https://start.example/";

pub(super) fn open_page(m: &Mac, window: &WindowId, url: &str) -> TabId {
    let tab = NewTab {
        url: Some(url.into()),
        ..NewTab::default()
    };
    let window = window.clone();
    let made = m.store.dispatch(Action::NewTab { window, tab });
    made.unwrap().tab.unwrap()
}

pub(super) fn pin_page(m: &Mac, window: &WindowId, url: &str) {
    let tab = open_page(m, window, url);
    let pin = Some(TabPin::Row);
    edit(m, Action::SetPin { tab, pin });
}

pub(super) fn tab_on(m: &Mac, url: &str) -> TabId {
    let s = m.store.snapshot();
    let mut tabs = s.tabs.values();
    tabs.find(|t| t.pin_home() == url).expect(url).id.clone()
}

pub(super) fn show(m: &Mac, tab: &TabId, page: TabPage) {
    m.store.edit(|s| {
        let mut next = s.clone();
        let tab = Arc::make_mut(&mut next.tabs).get_mut(tab)?;
        Arc::make_mut(tab).page = page.clone();
        Some((next, ()))
    });
}

pub(super) fn is_pin(m: &Mac, tab: &TabId) -> bool {
    m.store.snapshot().in_pinned_container(tab.as_str())
}

fn pins(m: &Mac) -> BTreeSet<String> {
    let s = m.store.snapshot();
    let pinned = s
        .tabs
        .values()
        .filter(|t| s.in_pinned_container(t.id.as_str()));
    pinned.map(|t| t.pin_home().to_owned()).collect()
}

pub(super) fn rounds(macs: &[&Mac]) {
    for _ in 0..4 {
        for m in macs {
            m.cycles(1);
        }
    }
}

fn synced<const N: usize>(names: [&str; N], pages: &[&str]) -> (tempfile::TempDir, [Mac; N]) {
    let (folder, macs) = (tmp(), names.map(mac));
    let windows = macs
        .each_ref()
        .map(|m| open_win(&m.store, &default_profile(), Some(START)));
    for url in pages {
        pin_page(&macs[0], &windows[0], url);
    }
    macs[0].turn_on_dir(folder.path());
    for m in &macs[1..] {
        let words = macs[0].words();
        m.engine.enter_phrase(&pstr(folder.path()), &words).unwrap();
        m.cycles(2);
    }
    rounds(&macs.each_ref());
    let pinned: BTreeSet<String> = pages.iter().map(|p| (*p).to_owned()).collect();
    for m in &macs {
        assert_eq!(pins(m), pinned, "{}", m.name);
    }
    (folder, macs)
}

pub(super) fn tidy(m: &Mac, tab: &TabId, scope: TidyScope) -> Tidied {
    let s = m.store.snapshot();
    let window = s.tabs[tab].window_id.clone();
    let plan = tidy_plan_in(&s, window.as_str(), None, scope).expect("a plan");
    let tidied = tidied_in(&s, window.as_str(), &plan, scope).expect("a record");
    assert!(tidied.moved.contains(tab));
    let profile = None;
    edit(
        m,
        match scope {
            TidyScope::Pins => Action::TidyPins { window },
            TidyScope::Tabs => Action::TidyTabs { window, profile },
        },
    );
    tidied
}

pub(super) fn undo_if_offered(m: &Mac, tidied: Tidied) {
    if can_undo_tidy(&m.store.snapshot(), &tidied) {
        edit(m, Action::UntidyTabs { tidied });
    }
}

#[test]
fn undoing_tidy_tabs_after_a_sync_keeps_a_pin_that_came_back() {
    let (_folder, [away, remover, tidier]) = synced(["away", "remover", "tidier"], &[MINE]);
    let mine = tab_on(&tidier, MINE);
    show(&tidier, &mine, TabPage::LOADED);
    let tab = mine.clone();
    edit(&tidier, Action::ActivateTab { tab });
    let tab = tab_on(&remover, MINE);
    show(&remover, &tab, TabPage::LOADED);
    edit(&remover, Action::SetPin { tab, pin: None });
    rounds(&[&remover, &tidier]);
    assert!(tidier.store.snapshot().tabs.contains_key(&mine) && !is_pin(&tidier, &mine));

    let window = tidier.store.snapshot().tabs[&mine].window_id.clone();
    open_page(&tidier, &window, OTHER);
    let tidied = tidy(&tidier, &mine, TidyScope::Tabs);
    let tabs = vec![tab_on(&away, MINE)];
    let name = "Came back".to_owned();
    let pinned = true;
    edit(&away, Action::GroupTabs { tabs, name, pinned });
    let all = [&away, &remover, &tidier];
    rounds(&all);
    assert!(is_pin(&tidier, &mine));

    undo_if_offered(&tidier, tidied);
    rounds(&all);
    for m in all {
        assert_eq!(pins(m), BTreeSet::from([MINE.to_owned()]), "{}", m.name);
    }
}

#[test]
fn undoing_tidy_pins_after_a_sync_leaves_a_removed_pin_removed() {
    for page in [TabPage::LOADED, TabPage::ASLEEP] {
        let (_folder, [tidier, remover]) = synced(["tidier", "remover"], &[MINE, OTHER]);
        let both = [&tidier, &remover];
        let mine = tab_on(&tidier, MINE);
        let tab = mine.clone();
        edit(&tidier, Action::ActivateTab { tab });
        show(&tidier, &mine, page.clone());
        let tidied = tidy(&tidier, &mine, TidyScope::Pins);
        rounds(&both);
        let tabs = vec![tab_on(&remover, MINE)];
        edit(&remover, Action::RemoveFromGroups { tabs });
        rounds(&both);
        let left = BTreeSet::from([OTHER.to_owned()]);
        assert_eq!(pins(&tidier), left, "{page:?}");

        undo_if_offered(&tidier, tidied);
        rounds(&both);
        for m in both {
            assert_eq!(pins(m), left, "{} {page:?}", m.name);
        }
    }
}
