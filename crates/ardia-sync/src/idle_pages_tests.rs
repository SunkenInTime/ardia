use std::collections::HashSet;

use ardia_state::actions::{Action, PageUpdate, ProfilePatch};
use ardia_state::model::TabPin;
use ardia_state::settings::SettingsPatch;
use ardia_state::{ProfileId, TabId, WindowId};

use super::tests::{Mac, folder_files, mac, open_win, pstr, tmp};

const PAGE: &str = "https://chat.example/";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Second {
    None,
    Behind,
    InFront,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shared {
    OpenTab,
    Tile,
    GroupMember,
}

fn profile() -> ProfileId {
    ProfileId::new("default")
}

fn shared_tab(m: &Mac) -> TabId {
    let s = m.store.snapshot();
    let mut copies: Vec<_> = s
        .tabs
        .values()
        .filter(|t| t.url.starts_with(PAGE))
        .collect();
    copies.sort_by_key(|t| !t.page.has_page());
    copies.first().expect("the shared tab is here").id.clone()
}

fn show(m: &Mac, url: &str, title: &str) {
    show_in(m, shared_tab(m), url, title);
}

fn show_in(m: &Mac, tab: TabId, url: &str, title: &str) {
    let update = PageUpdate {
        url: Some(url.into()),
        title: Some(title.into()),
        ..PageUpdate::default()
    };
    m.store
        .dispatch(Action::UpdatePage { tab, update })
        .unwrap();
    assert_eq!(there(m), (url.to_owned(), title.to_owned()));
}

fn share(m: &Mac, tab: TabId, shared: Shared) {
    let act = match shared {
        Shared::Tile => Action::SetPin {
            tab,
            pin: Some(TabPin::TILE),
        },
        Shared::GroupMember => Action::GroupTabs {
            tabs: vec![tab],
            name: "Work".to_owned(),
            pinned: true,
        },
        Shared::OpenTab => Action::UpdateProfile {
            profile: profile(),
            patch: ProfilePatch {
                sync_tabs: Some(true),
                ..ProfilePatch::default()
            },
        },
    };
    m.store.dispatch(act).unwrap();
    if shared == Shared::OpenTab {
        assert!(m.engine.set_open_tabs_synced(&profile(), true));
    }
}

fn round(macs: &[Mac]) {
    for m in macs {
        m.cycles(1);
    }
}

fn three_macs(shared: Shared) -> (tempfile::TempDir, Vec<Mac>) {
    let folder = tmp();
    let macs = vec![mac("one"), mac("two"), mac("three")];
    let path = pstr(folder.path());
    let win = open_win(&macs[0].store, &profile(), Some(PAGE));
    macs[0].engine.turn_on(&path).unwrap();
    macs[0].cycles(1);
    let tab = macs[0].store.snapshot().windows[&win].tab_ids[0].clone();
    share(&macs[0], tab, shared);
    macs[0].cycles(2);
    for m in &macs[1..] {
        m.engine.enter_phrase(&path, &macs[0].words()).unwrap();
        open_win(&m.store, &profile(), None);
    }
    for _ in 0..8 {
        round(&macs);
    }
    (folder, macs)
}

fn goes_quiet(shared: Shared, second: Second, page_of: impl Fn(usize) -> String) {
    let (folder, macs) = three_macs(shared);
    for (i, m) in macs.iter().enumerate() {
        show(m, &page_of(i), &format!("({i}) Chat"));
        if second != Second::None {
            let first = m.store.snapshot().tabs[&shared_tab(m)].window_id.clone();
            open_win(&m.store, &profile(), None);
            if second == Second::Behind {
                let window = first;
                m.store.dispatch(Action::FocusWindow { window }).unwrap();
            }
        }
    }
    let files = || -> HashSet<_> { folder_files(folder.path()).into_iter().collect() };
    let mut known = files();
    let mut writes = Vec::new();
    for _ in 0..12 {
        round(&macs);
        let now = files();
        writes.push(now.difference(&known).count());
        known = now;
    }
    eprintln!("{shared:?} {second:?}: new files per idle round {writes:?}");
    assert!(
        writes[4..].iter().all(|n| *n == 0),
        "{shared:?}: {writes:?}"
    );
    for (i, m) in macs.iter().enumerate() {
        let s = m.store.snapshot();
        let tab = &s.tabs[&shared_tab(m)];
        assert_eq!(tab.url, page_of(i), "sync moved a loaded page");
    }
}

#[test]
fn idle_macs_showing_one_open_tab_with_other_titles_stop_writing() {
    goes_quiet(Shared::OpenTab, Second::None, |_| PAGE.to_owned());
}

#[test]
fn idle_macs_showing_one_pinned_tab_with_other_titles_stop_writing() {
    goes_quiet(Shared::Tile, Second::None, |_| PAGE.to_owned());
}

#[test]
fn idle_macs_showing_other_pages_of_one_pinned_group_tab_stop_writing() {
    goes_quiet(Shared::GroupMember, Second::None, |i| format!("{PAGE}{i}"));
}

#[test]
fn an_unloaded_copy_in_a_second_window_does_not_start_the_writing_again() {
    for second in [Second::Behind, Second::InFront] {
        goes_quiet(Shared::Tile, second, |_| PAGE.to_owned());
        goes_quiet(Shared::GroupMember, second, |i| format!("{PAGE}{i}"));
    }
}

fn there(m: &Mac) -> (String, String) {
    let s = m.store.snapshot();
    let tab = &s.tabs[&shared_tab(m)];
    (tab.url.clone(), tab.title.clone())
}

#[test]
fn a_page_opened_after_the_macs_went_quiet_still_reaches_a_mac_that_has_it_unloaded() {
    let (_folder, macs) = three_macs(Shared::GroupMember);
    for page in ["first", "second", "first"] {
        for m in &macs[..2] {
            let url = format!("{PAGE}{page}");
            show(m, &url, page);
            for _ in 0..3 {
                round(&macs);
            }
            assert_eq!(there(&macs[2]), (url, page.to_owned()));
        }
    }
}

#[test]
fn going_back_right_after_sync_changed_an_unloaded_page_still_goes_out() {
    let (_folder, macs) = three_macs(Shared::GroupMember);
    let first = format!("{PAGE}first");
    show(&macs[2], &first, "first");
    for _ in 0..3 {
        round(&macs);
    }
    assert_eq!(there(&macs[1]).0, first);
    let tabs = vec![shared_tab(&macs[2])];
    macs[2].store.dispatch(Action::SleepTabs { tabs }).unwrap();
    let second = format!("{PAGE}second");
    show(&macs[0], &second, "second");
    macs[0].cycles(1);
    macs[2].cycles(1);
    assert_eq!(there(&macs[2]).0, second, "the unloaded copy follows");
    show(&macs[2], &first, "first");
    for _ in 0..3 {
        round(&macs);
    }
    assert_eq!(there(&macs[1]).0, first, "the page opened here went out");
}

fn close_the_profiles_windows(m: &Mac) {
    let id = ProfileId::new("other");
    let act = Action::CreateProfileAs {
        id: id.clone(),
        name: "Other".into(),
        color: None,
        icon: None,
    };
    m.store.dispatch(act).unwrap();
    let kept = open_win(&m.store, &id, None);
    let s = m.store.snapshot();
    for window in s.windows.keys().filter(|w| **w != kept) {
        let window = window.clone();
        m.store.dispatch(Action::CloseWindow { window }).unwrap();
    }
}

fn parked_page(m: &Mac) -> String {
    let s = m.store.snapshot();
    let parked = &s.persisted.parked_pins[&profile()].tabs;
    assert_eq!(parked.len(), 1);
    parked[0].snapshot.url.clone()
}

#[test]
fn going_back_right_after_sync_changed_a_page_in_a_closed_window_still_goes_out() {
    let (_folder, macs) = three_macs(Shared::GroupMember);
    close_the_profiles_windows(&macs[2]);
    for _ in 0..3 {
        round(&macs);
    }
    assert_eq!(parked_page(&macs[2]), PAGE);
    let second = format!("{PAGE}second");
    show(&macs[0], &second, "second");
    macs[0].cycles(1);
    macs[2].cycles(1);
    assert_eq!(parked_page(&macs[2]), second, "the kept pin follows");
    open_win(&macs[2].store, &profile(), None);
    show(&macs[2], PAGE, "back");
    for _ in 0..3 {
        round(&macs);
    }
    let expected = (PAGE.to_owned(), "back".to_owned());
    assert_eq!(there(&macs[1]), expected, "the page opened here went out");
}

#[test]
fn a_page_in_a_closed_window_goes_out_although_somebody_renamed_the_pin() {
    let (_folder, macs) = three_macs(Shared::GroupMember);
    let act = Action::RenameTab {
        tab: shared_tab(&macs[0]),
        title: Some("Team".to_owned()),
    };
    macs[0].store.dispatch(act).unwrap();
    macs[0].cycles(1);
    let act = Action::UpdateSettings {
        patch: SettingsPatch::new().set("pinnedTabsReopenAtPinnedUrl", false),
        from_sync: false,
    };
    macs[2].store.dispatch(act).unwrap();
    let second = format!("{PAGE}second");
    show(&macs[2], &second, "second");
    close_the_profiles_windows(&macs[2]);
    assert_eq!(parked_page(&macs[2]), second);
    macs[2].cycles(1);
    macs[1].cycles(1);
    assert_eq!(parked_page(&macs[2]), second);
    assert_eq!(there(&macs[1]).0, second);
}

#[test]
fn a_title_that_changes_before_every_sync_is_not_sent_every_time() {
    for shared in [Shared::OpenTab, Shared::Tile] {
        let (_folder, macs) = three_macs(shared);
        let mut arrived = vec![there(&macs[2]).1];
        for n in 0..12 {
            show(&macs[0], PAGE, &format!("{n} new"));
            round(&macs);
            arrived.push(there(&macs[2]).1);
        }
        arrived.dedup();
        assert!((2..=3).contains(&arrived.len()), "{shared:?}: {arrived:?}");
    }
}

#[test]
fn a_title_waiting_to_go_out_goes_with_the_tabs_next_other_change() {
    let (_folder, macs) = three_macs(Shared::Tile);
    for n in 0..4 {
        show(&macs[0], PAGE, &format!("{n} new"));
        round(&macs);
    }
    assert_ne!(there(&macs[2]).1, "3 new", "the title rests");
    let rename = |title: &str| {
        let act = Action::RenameTab {
            tab: shared_tab(&macs[0]),
            title: Some(title.to_owned()),
        };
        macs[0].store.dispatch(act).unwrap();
        round(&macs);
        let s = macs[2].store.snapshot();
        let tab = &s.tabs[&shared_tab(&macs[2])];
        assert_eq!(tab.custom_title.as_deref(), Some(title));
        tab.title.clone()
    };
    assert_eq!(rename("Team"), "3 new");
    show(&macs[1], &format!("{PAGE}other"), "Other");
    show(&macs[0], PAGE, "4 new");
    round(&macs);
    assert_ne!(there(&macs[2]).1, "4 new", "the title rests again");
    assert_eq!(rename("Friends"), "4 new");
}

#[test]
fn a_page_opened_in_one_window_goes_out_though_another_window_sent_it_before() {
    let (_folder, macs) = three_macs(Shared::GroupMember);
    let m = &macs[2];
    let page = |name: &str| format!("{PAGE}{name}");
    let focus = |window: &WindowId| {
        let window = window.clone();
        m.store.dispatch(Action::FocusWindow { window }).unwrap();
    };
    let elsewhere = |name: &str| {
        show(&macs[0], &page(name), name);
        macs[0].cycles(1);
        m.cycles(1);
    };
    show(m, &page("first"), "first");
    for _ in 0..3 {
        round(&macs);
    }
    let one = shared_tab(m);
    let window_one = m.store.snapshot().tabs[&one].window_id.clone();
    let window_two = open_win(&m.store, &profile(), None);
    elsewhere("second");
    let s = m.store.snapshot();
    let mut copies = s.windows[&window_two].tab_ids.iter();
    let two = copies.find(|id| s.tabs[*id].url.starts_with(PAGE));
    let two = two.expect("window two has a copy").clone();
    assert_eq!(s.tabs[&two].url, page("second"));
    focus(&window_one);
    m.cycles(1);
    elsewhere("third");
    let tabs = vec![one.clone()];
    m.store.dispatch(Action::SleepTabs { tabs }).unwrap();
    let s = m.store.snapshot();
    assert!(!s.tabs[&one].page.has_page() && s.tabs[&one].url == page("first"));
    assert_eq!(s.tabs[&two].url, page("second"), "each copy keeps its page");
    focus(&window_two);
    show_in(m, two, &page("first"), "first");
    for _ in 0..3 {
        round(&macs);
    }
    assert_eq!(there(&macs[1]).0, page("first"));
}
