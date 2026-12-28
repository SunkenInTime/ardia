use std::sync::Arc;

use ardia_state::actions::{Action, NewTab};
use ardia_state::groups::{depth, pinned_group_members};
use ardia_state::model::TabPin;
use ardia_state::sync_engine::hlc::Clock;
use ardia_state::{BrowserState, GroupId, TabId, WindowId};

use crate::rebase_tests::default_profile;
use crate::tests::{Mac, mac, open_win, pstr, tmp};

const MAIL: &str = "https://mail.example/";
const DOCS: &str = "https://docs.example/";
const NEWS: &str = "https://news.example/";
const PLAN: &str = "https://plan.example/";

fn edit(m: &Mac, action: Action) {
    let before = m.store.snapshot();
    m.store.dispatch(action).unwrap();
    m.engine.note_pin_choices(&before, &m.store.snapshot());
}

fn window(m: &Mac) -> WindowId {
    let s = m.store.snapshot();
    s.main_window_for(Some(&default_profile())).unwrap().clone()
}

fn open(m: &Mac, url: &str) -> TabId {
    let tab = NewTab {
        url: Some(url.into()),
        ..NewTab::default()
    };
    let window = window(m);
    let made = m.store.dispatch(Action::NewTab { window, tab }).unwrap();
    made.tab.unwrap()
}

fn tab_at(m: &Mac, url: &str) -> TabId {
    let s = m.store.snapshot();
    let mut tabs = s.tabs.values();
    tabs.find(|t| t.pin_home() == url).expect(url).id.clone()
}

fn folder(m: &Mac, name: &str) -> GroupId {
    let s = m.store.snapshot();
    let mut groups = s.groups.values();
    groups.find(|g| g.name == name).expect(name).id.clone()
}

fn group(m: &Mac, name: &str, tabs: Vec<TabId>) {
    let name = name.to_owned();
    edit(
        m,
        Action::GroupTabs {
            tabs,
            name,
            pinned: true,
        },
    );
}

fn nest(m: &Mac, child: &str, parent: &str) {
    let group = folder(m, child);
    let parent = Some(folder(m, parent));
    let nest = Action::MoveGroup {
        group,
        before: None,
        pinned: true,
        parent,
    };
    edit(m, nest);
}

fn settle(macs: &[&Mac]) {
    for _ in 0..6 {
        for m in macs {
            m.cycles(1);
        }
    }
}

fn pins(s: &BrowserState) -> Vec<String> {
    let members = pinned_group_members(&s.groups);
    let mut pins = Vec::new();
    for t in s.tabs.values() {
        let is_member = members.contains(&t.id);
        assert!(
            !(t.pin.is_some() && is_member),
            "loose and in a folder: {t:?}"
        );
        if t.pin.is_none() && !is_member {
            continue;
        }
        let holding = s
            .groups
            .values()
            .filter(|g| g.pinned && g.tab_ids.contains(&t.id));
        let mut holding: Vec<_> = holding.collect();
        holding.sort_by_key(|g| depth(&s.groups, g.id.as_str()));
        let path: Vec<&str> = holding.iter().map(|g| g.name.as_str()).collect();
        pins.push(format!("{} {}", path.join("/"), t.pin_home()));
    }
    pins.sort();
    pins
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    IntoANewFolder,
    WithANewPage,
    IntoAFolderInAnother,
    IntoAFolderInANewOne,
    IntoASyncedFolder,
    OutOfAFolder,
}

impl Move {
    const ALL: [Move; 6] = [
        Move::IntoANewFolder,
        Move::WithANewPage,
        Move::IntoAFolderInAnother,
        Move::IntoAFolderInANewOne,
        Move::IntoASyncedFolder,
        Move::OutOfAFolder,
    ];

    fn page(self) -> &'static str {
        match self {
            Move::OutOfAFolder => DOCS,
            _ => MAIL,
        }
    }

    fn make(self, m: &Mac) {
        let tab = tab_at(m, self.page());
        match self {
            Move::IntoANewFolder => group(m, "New", vec![tab]),
            Move::WithANewPage => {
                let page = open(m, PLAN);
                group(m, "New", vec![tab, page]);
            }
            Move::IntoAFolderInAnother => {
                group(m, "New", vec![tab]);
                nest(m, "New", "Work");
            }
            Move::IntoAFolderInANewOne => {
                let page = open(m, PLAN);
                group(m, "Outer", vec![page]);
                group(m, "New", vec![tab]);
                nest(m, "New", "Outer");
            }
            Move::IntoASyncedFolder => {
                let group = folder(m, "Work");
                let tabs = vec![tab];
                edit(m, Action::DropIntoGroup { group, tabs });
            }
            Move::OutOfAFolder => {
                let pin = Some(TabPin::Row);
                edit(m, Action::SetPin { tab, pin });
            }
        }
    }

    fn lands(self) -> Vec<String> {
        let mail = match self {
            Move::IntoANewFolder | Move::WithANewPage => "New",
            Move::IntoAFolderInAnother => "Work/New",
            Move::IntoAFolderInANewOne => "Outer/New",
            Move::IntoASyncedFolder => "Work",
            Move::OutOfAFolder => "",
        };
        let mut pins = vec![format!("{mail} {MAIL}"), format!("Work {NEWS}")];
        let docs = if self == Move::OutOfAFolder {
            ""
        } else {
            "Work"
        };
        pins.push(format!("{docs} {DOCS}"));
        match self {
            Move::WithANewPage => pins.push(format!("New {PLAN}")),
            Move::IntoAFolderInANewOne => pins.push(format!("Outer {PLAN}")),
            _ => (),
        }
        pins.sort();
        pins
    }
}

fn two_computers() -> ([Mac; 2], tempfile::TempDir) {
    let folder = tmp();
    let macs = [mac("pc-stays"), mac("pc-rejoins")];
    let [stays, rejoins] = &macs;
    open_win(&stays.store, &default_profile(), None);
    open_win(&rejoins.store, &default_profile(), None);
    let tab = open(stays, MAIL);
    let pin = Some(TabPin::Row);
    edit(stays, Action::SetPin { tab, pin });
    let pages = vec![open(stays, DOCS), open(stays, NEWS)];
    group(stays, "Work", pages);
    let path = pstr(folder.path());
    stays.engine.turn_on(&path).unwrap();
    stays.cycles(2);
    rejoins.engine.enter_phrase(&path, &stays.words()).unwrap();
    settle(&[rejoins, stays]);
    (macs, folder)
}

fn rejoin(m: &Mac, from: &Mac, folder: &tempfile::TempDir) {
    let words = from.words();
    m.engine.stop(false);
    m.engine.enter_phrase(&pstr(folder.path()), &words).unwrap();
}

#[test]
fn a_move_that_was_not_sent_before_a_rejoin_reaches_the_other_computer() {
    for made in Move::ALL {
        for syncs_first in [false, true] {
            let ([stays, rejoins], folder) = two_computers();
            made.make(&rejoins);
            if syncs_first {
                rejoins.cycles(1);
            }
            rejoin(&rejoins, &stays, &folder);
            settle(&[&rejoins, &stays]);
            let want = made.lands();
            for m in [&stays, &rejoins] {
                let found = pins(&m.store.snapshot());
                assert_eq!(
                    found, want,
                    "{made:?}, synced first {syncs_first}, {}",
                    m.name
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Later {
    IntoAFolder,
    TopApp,
    Removed,
}

impl Later {
    fn make(self, m: &Mac) {
        let tab = tab_at(m, MAIL);
        match self {
            Later::IntoAFolder => group(m, "Later", vec![tab]),
            Later::TopApp => set_pin(m, TabPin::TILE),
            Later::Removed => edit(m, Action::SetPin { tab, pin: None }),
        }
    }

    fn lands(self) -> Vec<String> {
        match self {
            Later::IntoAFolder => vec![format!("Later {MAIL}")],
            Later::TopApp => vec![format!(" {MAIL}")],
            Later::Removed => Vec::new(),
        }
    }
}

fn last_stamp(m: &Mac) -> String {
    let edited = m.engine.edit_clock.lock().last();
    let inner = m.engine.inner.lock();
    let synced = inner.clock.as_ref().map(Clock::last);
    synced.unwrap_or_default().max(edited)
}

fn change_next(later: &Mac, earlier: &Mac, now: i64) {
    let (before, own) = (last_stamp(earlier), last_stamp(later));
    let device = later.engine.doc.lock().device_id.clone();
    let clock = || {
        let device = device.as_deref().unwrap_or_default();
        let mut clock = Clock::with_clock(device, Some(&own), Arc::new(move || now));
        clock.observe(&before);
        clock
    };
    let mut inner = later.engine.inner.lock();
    if inner.clock.is_some() {
        inner.clock = Some(clock());
    }
    *later.engine.edit_clock.lock() = clock();
}

fn is_top_app(m: &Mac) -> bool {
    let s = m.store.snapshot();
    let pin = s.tabs[&tab_at(m, MAIL)].pin.clone();
    pin.is_some_and(|pin| pin.is_tile())
}

fn set_pin(m: &Mac, pin: TabPin) {
    let tab = tab_at(m, MAIL);
    let pin = Some(pin);
    edit(m, Action::SetPin { tab, pin });
}

#[test]
fn a_later_change_on_the_other_computer_wins_over_a_move_that_was_not_sent() {
    let now = ardia_state::store::now_ms();
    let moves = Move::ALL.into_iter().filter(|made| made.page() == MAIL);
    for made in moves {
        for later in [Later::IntoAFolder, Later::TopApp, Later::Removed] {
            for shown in [false, true] {
                let case = format!("{made:?}, later {later:?}, shown {shown}");
                let ([stays, rejoins], folder) = two_computers();
                made.make(&rejoins);
                if shown {
                    let tab = tab_at(&rejoins, MAIL);
                    edit(&rejoins, Action::ActivateTab { tab });
                }
                rejoins.engine.stop(false);
                change_next(&stays, &rejoins, now);
                later.make(&stays);
                stays.cycles(1);
                let (path, words) = (pstr(folder.path()), stays.words());
                rejoins.engine.enter_phrase(&path, &words).unwrap();
                settle(&[&rejoins, &stays]);
                let found = [&stays, &rejoins].map(|m| pins(&m.store.snapshot()));
                assert_eq!(found[0], found[1], "{case}");
                let mail = found[0].iter().filter(|pin| pin.ends_with(MAIL));
                assert_eq!(mail.cloned().collect::<Vec<_>>(), later.lands(), "{case}");
                if later == Later::TopApp {
                    assert!(is_top_app(&stays) && is_top_app(&rejoins), "{case}");
                }
            }
        }
    }
}

#[test]
fn a_pin_that_went_through_a_folder_to_the_top_apps_before_a_rejoin_stays_there() {
    let now = ardia_state::store::now_ms();
    for changed_later in [false, true] {
        let ([stays, rejoins], folder) = two_computers();
        assert!(!is_top_app(&stays) && !is_top_app(&rejoins));
        rejoins.engine.stop(false);
        group(&rejoins, "New", vec![tab_at(&rejoins, MAIL)]);
        set_pin(&rejoins, TabPin::TILE);
        if changed_later {
            change_next(&stays, &rejoins, now);
            set_pin(&stays, TabPin::TILE);
            set_pin(&stays, TabPin::Row);
            stays.cycles(1);
        }
        let words = stays.words();
        let path = pstr(folder.path());
        rejoins.engine.enter_phrase(&path, &words).unwrap();
        settle(&[&rejoins, &stays]);
        for m in [&stays, &rejoins] {
            let case = format!("changed later {changed_later}, {}", m.name);
            assert_eq!(is_top_app(m), !changed_later, "{case}");
            let found = pins(&m.store.snapshot());
            assert!(found.contains(&format!(" {MAIL}")), "{case}: {found:?}");
        }
    }
}

fn meet(rejoins: &Mac, stays: &Mac, folder: &tempfile::TempDir) -> Vec<String> {
    let (path, words) = (pstr(folder.path()), stays.words());
    rejoins.engine.enter_phrase(&path, &words).unwrap();
    settle(&[rejoins, stays]);
    let found = [stays, rejoins].map(|m| pins(&m.store.snapshot()));
    assert_eq!(found[0], found[1], "the computers differ");
    let [found, _] = found;
    found
}

fn in_both_orders(
    shared: impl Fn(&Mac),
    own: impl Fn(&Mac),
    check: impl Fn(bool, Vec<String>, [&Mac; 2]),
) {
    let now = ardia_state::store::now_ms();
    for own_is_later in [false, true] {
        let ([stays, rejoins], folder) = two_computers();
        let page = open(&stays, PLAN);
        group(&stays, "Other", vec![page]);
        let page = open(&stays, "https://team.example/");
        group(&stays, "Inner", vec![page]);
        nest(&stays, "Inner", "Work");
        settle(&[&stays, &rejoins]);
        rejoins.engine.stop(false);
        let change = |m: &Mac, is_shared: bool, after: &Mac| {
            change_next(m, after, now);
            if is_shared {
                shared(m);
                m.cycles(1);
            } else {
                own(m);
            }
        };
        if own_is_later {
            change(&stays, true, &rejoins);
            change(&rejoins, false, &stays);
        } else {
            change(&rejoins, false, &stays);
            change(&stays, true, &rejoins);
        }
        let found = meet(&rejoins, &stays, &folder);
        check(own_is_later, found, [&stays, &rejoins]);
    }
}

fn mail_in(m: &Mac, name: &str) {
    let tabs = vec![tab_at(m, MAIL)];
    let group = folder(m, name);
    edit(m, Action::DropIntoGroup { group, tabs });
}

fn place_of_mail(found: &[String]) -> Option<&str> {
    let mut mail = found.iter().filter_map(|pin| pin.strip_suffix(MAIL));
    let place = mail.next().map(str::trim_end);
    assert_eq!(mail.next(), None, "{found:?}");
    place
}

#[test]
fn of_a_removal_and_a_move_the_newer_one_wins() {
    let remove = |m: &Mac| {
        let tab = tab_at(m, MAIL);
        edit(m, Action::SetPin { tab, pin: None });
    };
    in_both_orders(
        remove,
        |m| mail_in(m, "Work"),
        |own_is_later, found, _| {
            let want = own_is_later.then_some("Work");
            assert_eq!(place_of_mail(&found), want, "{own_is_later}: {found:?}");
        },
    );
    let into_a_new_one = |m: &Mac| group(m, "New", vec![tab_at(m, MAIL)]);
    in_both_orders(remove, into_a_new_one, |own_is_later, found, _| {
        let want = own_is_later.then_some("New");
        assert_eq!(place_of_mail(&found), want, "{own_is_later}: {found:?}");
    });
}

#[test]
fn of_a_removal_and_a_change_to_a_top_app_the_newer_one_wins() {
    let remove = |m: &Mac| {
        let tab = tab_at(m, MAIL);
        edit(m, Action::SetPin { tab, pin: None });
    };
    let to_the_top_apps = |m: &Mac| set_pin(m, TabPin::TILE);
    in_both_orders(remove, to_the_top_apps, |own_is_later, found, macs| {
        let want = own_is_later.then_some("");
        assert_eq!(place_of_mail(&found), want, "{own_is_later}: {found:?}");
        assert!(
            !own_is_later || macs.iter().all(|m| is_top_app(m)),
            "{found:?}"
        );
    });
}

#[test]
fn a_folder_that_was_ungrouped_comes_back_only_for_a_newer_move_into_it() {
    for name in ["Other", "Inner"] {
        let ungroup = |m: &Mac| {
            edit(
                m,
                Action::Ungroup {
                    group: folder(m, name),
                },
            )
        };
        in_both_orders(
            ungroup,
            |m| mail_in(m, name),
            |own_is_later, found, _| {
                let place = place_of_mail(&found).expect("Mail is still a pin");
                let is_in_it = place.split('/').any(|folder| folder == name);
                assert_eq!(is_in_it, own_is_later, "{name}, {own_is_later}: {found:?}");
            },
        );
    }
}

#[test]
fn a_page_moved_into_a_folder_goes_along_when_that_folder_was_moved_elsewhere() {
    let cases = [
        ("Inner", "Other", "Other/Inner"),
        ("Other", "Work", "Work/Other"),
        ("Other", "Inner", "Work/Inner/Other"),
    ];
    for (name, into, want) in cases {
        let move_it = |m: &Mac| nest(m, name, into);
        in_both_orders(
            move_it,
            |m| mail_in(m, name),
            |own_is_later, found, _| {
                assert_eq!(
                    place_of_mail(&found),
                    Some(want),
                    "{own_is_later}: {found:?}"
                );
            },
        );
    }
    let to_the_top = |m: &Mac| {
        let group = folder(m, "Inner");
        let out = Action::MoveGroup {
            group,
            before: None,
            pinned: true,
            parent: None,
        };
        edit(m, out);
    };
    in_both_orders(
        to_the_top,
        |m| mail_in(m, "Inner"),
        |own_is_later, found, _| {
            assert_eq!(
                place_of_mail(&found),
                Some("Inner"),
                "{own_is_later}: {found:?}"
            );
        },
    );
}

#[test]
fn of_two_pins_only_the_one_moved_after_the_ungrouping_brings_the_folder_back() {
    const SECOND: &str = "https://second.example/";
    let now = ardia_state::store::now_ms();
    for older in [MAIL, SECOND] {
        for newer_is_first in [false, true] {
            let newer = if older == MAIL { SECOND } else { MAIL };
            let ([stays, rejoins], folder) = two_computers();
            let tab = open(&stays, SECOND);
            let pin = Some(TabPin::Row);
            edit(&stays, Action::SetPin { tab, pin });
            settle(&[&stays, &rejoins]);
            let into_work = |url: &str| {
                let tabs = vec![tab_at(&rejoins, url)];
                let group = self::folder(&rejoins, "Work");
                edit(&rejoins, Action::DropIntoGroup { group, tabs });
            };
            rejoins.engine.stop(false);
            into_work(older);
            change_next(&stays, &rejoins, now);
            let group = self::folder(&stays, "Work");
            edit(&stays, Action::Ungroup { group });
            stays.cycles(1);
            change_next(&rejoins, &stays, now);
            into_work(newer);
            if newer_is_first {
                let order = Action::MoveTabs {
                    tabs: vec![tab_at(&rejoins, newer)],
                    window: window(&rejoins),
                    before: Some(tab_at(&rejoins, older)),
                };
                edit(&rejoins, order);
            }
            let case = format!("{older} is older, newer first {newer_is_first}");
            let own = pins(&rejoins.store.snapshot());
            assert!(own.contains(&format!("Work {MAIL}")), "{case}: {own:?}");
            assert!(own.contains(&format!("Work {SECOND}")), "{case}: {own:?}");
            let found = meet(&rejoins, &stays, &folder);
            assert!(
                found.contains(&format!("Work {newer}")),
                "{case}: {found:?}"
            );
            assert!(found.contains(&format!(" {older}")), "{case}: {found:?}");
        }
    }
}

#[test]
fn a_folder_comes_back_without_the_one_around_it_that_was_ungrouped_later() {
    const SECOND: &str = "https://second.example/";
    let now = ardia_state::store::now_ms();
    for second_is_first in [false, true] {
        let ([stays, rejoins], folder) = two_computers();
        let tab = open(&stays, SECOND);
        let pin = Some(TabPin::Row);
        edit(&stays, Action::SetPin { tab, pin });
        let page = open(&stays, PLAN);
        group(&stays, "Inner", vec![page]);
        nest(&stays, "Inner", "Work");
        settle(&[&stays, &rejoins]);
        rejoins.engine.stop(false);
        let ungroup = |name: &str| {
            change_next(&stays, &rejoins, now);
            let group = self::folder(&stays, name);
            edit(&stays, Action::Ungroup { group });
            stays.cycles(1);
            change_next(&rejoins, &stays, now);
        };
        ungroup("Inner");
        mail_in(&rejoins, "Inner");
        ungroup("Work");
        let tabs = vec![tab_at(&rejoins, SECOND)];
        let group = self::folder(&rejoins, "Work");
        edit(&rejoins, Action::DropIntoGroup { group, tabs });
        if second_is_first {
            let order = Action::MoveTabs {
                tabs: vec![tab_at(&rejoins, SECOND)],
                window: window(&rejoins),
                before: Some(tab_at(&rejoins, DOCS)),
            };
            edit(&rejoins, order);
        }
        let own = pins(&rejoins.store.snapshot());
        assert!(own.contains(&format!("Work/Inner {MAIL}")), "{own:?}");
        assert!(own.contains(&format!("Work {SECOND}")), "{own:?}");
        let found = meet(&rejoins, &stays, &folder);
        assert!(
            found.contains(&format!("Inner {MAIL}")),
            "{second_is_first}: {found:?}"
        );
        assert!(
            found.contains(&format!("Work {SECOND}")),
            "{second_is_first}: {found:?}"
        );
    }
}

#[test]
fn a_folder_and_the_one_around_it_come_back_together_for_a_newer_move() {
    let ungroup_both = |m: &Mac| {
        for name in ["Inner", "Work"] {
            let group = folder(m, name);
            edit(m, Action::Ungroup { group });
        }
    };
    in_both_orders(
        ungroup_both,
        |m| mail_in(m, "Inner"),
        |own_is_later, found, _| {
            let want = if own_is_later { "Work/Inner" } else { "" };
            assert_eq!(
                place_of_mail(&found),
                Some(want),
                "{own_is_later}: {found:?}"
            );
        },
    );
}

#[test]
fn a_new_folder_keeps_its_pages_and_stays_out_of_the_one_that_was_ungrouped_later() {
    const SECOND: &str = "https://second.example/";
    let now = ardia_state::store::now_ms();
    for case in 0..8 {
        let [brings_it_back, second_is_first, has_a_new_page] =
            [1, 2, 4].map(|bit| case & bit != 0);
        let ([stays, rejoins], folder) = two_computers();
        let tab = open(&stays, SECOND);
        let pin = Some(TabPin::Row);
        edit(&stays, Action::SetPin { tab, pin });
        settle(&[&stays, &rejoins]);
        rejoins.engine.stop(false);
        let mut inside = vec![tab_at(&rejoins, MAIL)];
        if has_a_new_page {
            inside.push(open(&rejoins, PLAN));
        }
        group(&rejoins, "New", inside);
        nest(&rejoins, "New", "Work");
        change_next(&stays, &rejoins, now);
        let work = self::folder(&stays, "Work");
        edit(&stays, Action::Ungroup { group: work });
        stays.cycles(1);
        change_next(&rejoins, &stays, now);
        if brings_it_back {
            let tabs = vec![tab_at(&rejoins, SECOND)];
            let group = self::folder(&rejoins, "Work");
            edit(&rejoins, Action::DropIntoGroup { group, tabs });
        }
        if second_is_first {
            let order = Action::MoveTabs {
                tabs: vec![tab_at(&rejoins, SECOND)],
                window: window(&rejoins),
                before: Some(tab_at(&rejoins, DOCS)),
            };
            edit(&rejoins, order);
        }
        let own = pins(&rejoins.store.snapshot());
        assert!(own.contains(&format!("Work/New {MAIL}")), "{own:?}");
        let found = meet(&rejoins, &stays, &folder);
        let second = if brings_it_back { "Work" } else { "" };
        let mut want = vec![format!("{second} {SECOND}"), format!("New {MAIL}")];
        if has_a_new_page {
            want.push(format!("New {PLAN}"));
        }
        want.sort();
        assert_eq!(
            found, want,
            "{brings_it_back} {second_is_first} {has_a_new_page}"
        );
    }
}

#[test]
fn a_new_page_brings_its_folder_back_only_if_it_was_put_there_after_the_ungrouping() {
    let now = ardia_state::store::now_ms();
    for case in 0..8 {
        let [is_in_a_new_folder, own_is_later, pin_follows] = [1, 2, 4].map(|bit| case & bit != 0);
        let case = format!(
            "new folder {is_in_a_new_folder}, own later {own_is_later}, a pin follows {pin_follows}"
        );
        let ([stays, rejoins], folder) = two_computers();
        rejoins.engine.stop(false);
        let page = open(&rejoins, PLAN);
        let put_it_there = || {
            if is_in_a_new_folder {
                group(&rejoins, "New", vec![page.clone()]);
                nest(&rejoins, "New", "Work");
            } else {
                let group = self::folder(&rejoins, "Work");
                let tabs = vec![page.clone()];
                edit(&rejoins, Action::DropIntoGroup { group, tabs });
            }
        };
        if !own_is_later {
            put_it_there();
        }
        change_next(&stays, &rejoins, now);
        let work = self::folder(&stays, "Work");
        edit(&stays, Action::Ungroup { group: work });
        stays.cycles(1);
        change_next(&rejoins, &stays, now);
        if own_is_later {
            put_it_there();
        }
        if pin_follows {
            mail_in(&rejoins, "Work");
        }
        let found = meet(&rejoins, &stays, &folder);
        let place = match (is_in_a_new_folder, own_is_later) {
            (true, true) => Some("Work/New"),
            (true, false) => Some("New"),
            (false, true) => Some("Work"),
            (false, false) => pin_follows.then_some("Work"),
        };
        let mail = if pin_follows { "Work" } else { "" };
        let mut want = vec![format!("{mail} {MAIL}")];
        want.extend(place.map(|place| format!("{place} {PLAN}")));
        want.sort();
        assert_eq!(found, want, "{case}");
        let s = rejoins.store.snapshot();
        assert!(s.tabs.contains_key(&page), "{case}: the page is gone");
        assert!(s.tabs[&page].pin.is_none(), "{case}: it became a loose pin");
    }
}

#[test]
fn a_page_opened_in_a_new_folder_stays_in_it_when_the_outer_one_was_ungrouped() {
    const SECOND: &str = "https://second.example/";
    let now = ardia_state::store::now_ms();
    for outer_comes_back in [false, true] {
        let ([stays, rejoins], folder) = two_computers();
        let tab = open(&stays, SECOND);
        let pin = Some(TabPin::Row);
        edit(&stays, Action::SetPin { tab, pin });
        settle(&[&stays, &rejoins]);
        rejoins.engine.stop(false);
        group(&rejoins, "New", vec![tab_at(&rejoins, MAIL)]);
        nest(&rejoins, "New", "Work");
        let tab = NewTab {
            url: Some(PLAN.into()),
            group: Some(self::folder(&rejoins, "New")),
            ..NewTab::default()
        };
        let window = window(&rejoins);
        edit(&rejoins, Action::NewTab { window, tab });
        let own = pins(&rejoins.store.snapshot());
        assert!(own.contains(&format!("Work/New {PLAN}")), "{own:?}");
        change_next(&stays, &rejoins, now);
        let work = self::folder(&stays, "Work");
        edit(&stays, Action::Ungroup { group: work });
        stays.cycles(1);
        change_next(&rejoins, &stays, now);
        if outer_comes_back {
            let tabs = vec![tab_at(&rejoins, SECOND)];
            let group = self::folder(&rejoins, "Work");
            edit(&rejoins, Action::DropIntoGroup { group, tabs });
        }
        let found = meet(&rejoins, &stays, &folder);
        for page in [MAIL, PLAN] {
            let is_there = found.contains(&format!("New {page}"));
            assert!(is_there, "{outer_comes_back}: {found:?}");
        }
    }
}
