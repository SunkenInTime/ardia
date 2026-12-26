use crate::common::{World, reloaded};
use ardia_state::BrowserState;
use ardia_state::actions::Action;
use ardia_state::closed::{
    HistoryKeys, can_undo_clear, cleared_histories_of, drop_history_keys_in_use,
    history_keys_to_clear, without_left_histories,
};
use ardia_state::ids::{IdGen, TabId, WindowId};
use ardia_state::model::TabPin;

pub fn cleared_by(state: &BrowserState, window: Option<&WindowId>) -> HistoryKeys {
    history_keys_to_clear(state, window)
}

pub fn sent(state: &BrowserState, cleared: &HistoryKeys) -> Vec<String> {
    let mut keys = cleared.clone();
    drop_history_keys_in_use(state, &mut keys);
    keys.into_iter().map(|(_, key)| key).collect()
}

fn needed_by_open_tabs(state: &BrowserState, sent: &[String]) -> Option<String> {
    state
        .tabs
        .values()
        .filter_map(|tab| tab.page.pending_restore())
        .find(|key| sent.iter().any(|one| one == key))
        .map(str::to_owned)
}

pub fn first_lost_history(world: &World, cleared: &HistoryKeys) -> Option<String> {
    let sent = sent(&world.state, cleared);
    if sent.is_empty() {
        return None;
    }
    let state = &world.state;
    let closed = &state.closed;
    let entries = closed
        .tabs
        .iter()
        .chain(closed.all_cleaned())
        .map(|c| &c.id)
        .chain(closed.windows.iter().map(|c| &c.id))
        .chain(
            closed
                .groups
                .iter()
                .chain(&closed.deleted_groups)
                .map(|c| &c.id),
        );
    let reopens = entries.map(|id| Action::RestoreClosed {
        id: id.clone(),
        window: None,
    });
    let undoes = state.cleared.keys().map(|window| Action::UndoClear {
        window: window.clone(),
    });
    let later = reopens.chain(undoes).filter_map(|action| {
        let mut after = World {
            state: state.clone(),
            ids: IdGen::with_launch("later"),
            now: world.now,
        };
        after.try_act(action).ok()?;
        needed_by_open_tabs(&after.state, &sent)
    });
    needed_by_open_tabs(state, &sent).or_else(|| later.into_iter().next())
}

fn clear(w: &mut World, window: &WindowId) -> HistoryKeys {
    let keys = cleared_by(&w.state, Some(window));
    w.act(Action::ClearRecentlyClosed {
        window: Some(window.clone()),
    });
    keys
}

fn sleep(w: &mut World, tab: &TabId) {
    w.act(Action::SleepTabs {
        tabs: vec![tab.clone()],
    });
}

#[test]
fn a_clear_names_every_tab_of_closed_tabs_windows_and_groups() {
    let mut w = World::new();
    let window = w.open();
    let lone = w.open_tab(&window, "https://lone.example/");
    let grouped = w.open_tab(&window, "https://grouped.example/");
    let group = w
        .act(Action::CreateGroup {
            tabs: vec![grouped.clone()],
            name: "Group".into(),
        })
        .group
        .expect("a group");
    w.close(&[&lone]);
    w.act(Action::CloseGroup { group });
    let other = w.open();
    let inside = w.open_tab(&other, "https://inside.example/");
    w.act(Action::CloseWindow { window: other });
    let keys = clear(&mut w, &window);
    let sent = sent(&w.state, &keys);
    for tab in [&lone, &grouped, &inside] {
        assert!(sent.contains(&tab.to_string()), "{tab} isn't in {sent:?}");
    }
    assert_eq!(first_lost_history(&w, &keys), None);
}

#[test]
fn everything_a_clear_names_waits_through_a_relaunch_until_the_engine_has_forgotten_it() {
    let mut w = World::new();
    let window = w.open();
    let profile = w.default_profile();
    let lone = w.open_tab(&window, "https://lone.example/");
    let grouped = w.open_tab(&window, "https://grouped.example/");
    let group = w
        .act(Action::CreateGroup {
            tabs: vec![grouped.clone()],
            name: "Group".into(),
        })
        .group
        .expect("a group");
    let kept = w.open_tab(&window, "https://kept.example/");
    w.close(&[&lone]);
    w.act(Action::CloseGroup { group });
    let other = w.open();
    let many: Vec<TabId> = (0..600)
        .map(|n| w.open_tab(&other, &format!("https://inside-{n}.example/")))
        .collect();
    w.act(Action::CloseWindow { window: other });
    assert_eq!(cleared_histories_of(&w.state, &profile), []);
    let keys = clear(&mut w, &window);
    w.state = reloaded(&w.state, w.now);
    let waiting = cleared_histories_of(&w.state, &profile);
    for tab in many.iter().chain([&lone, &grouped]) {
        let named = (profile.clone(), tab.to_string());
        assert!(waiting.contains(&named), "{tab} doesn't wait");
    }
    assert!(!waiting.contains(&(profile.clone(), kept.to_string())));
    assert_eq!(waiting.len(), sent(&w.state, &keys).len());
    let forgotten = without_left_histories(&w.state, &waiting).expect("rows went");
    assert_eq!(cleared_histories_of(&forgotten, &profile), []);
}

#[test]
fn a_clear_never_starts_from_open_tabs_that_were_not_closed() {
    let mut w = World::new();
    let window = w.open();
    let closed = w.open_tab(&window, "https://closed.example/");
    let asleep = w.open_tab(&window, "https://asleep.example/");
    let pinned = w.open_tab(&window, "https://pinned.example/");
    w.set_pin(&pinned, Some(TabPin::Row));
    w.open_tab(&window, "https://front.example/");
    w.open();
    sleep(&mut w, &asleep);
    sleep(&mut w, &pinned);
    w.close(&[&closed]);
    let keys = clear(&mut w, &window);
    assert_eq!(sent(&w.state, &keys), [closed.to_string()]);
}

#[test]
fn a_closed_pin_is_named_though_its_tab_stays_listed() {
    let mut w = World::new();
    let window = w.open();
    let pin = w.open_tab(&window, "https://pinned.example/");
    w.set_pin(&pin, Some(TabPin::Row));
    w.close(&[&pin]);
    assert!(w.state.tabs.contains_key(&pin));
    let keys = clear(&mut w, &window);
    assert_eq!(sent(&w.state, &keys), [pin.to_string()]);
}

#[test]
fn a_tab_reopened_before_the_call_goes_out_keeps_its_history() {
    let mut w = World::new();
    let window = w.open();
    let first = w.open_tab(&window, "https://first.example/");
    let second = w.open_tab(&window, "https://second.example/");
    w.close(&[&first]);
    w.close(&[&second]);
    let keys = cleared_by(&w.state, Some(&window));
    w.act(Action::ReopenClosed {
        window: Some(window.clone()),
    });
    clear(&mut w, &window);
    assert_eq!(sent(&w.state, &keys), [first.to_string()]);
    assert_eq!(first_lost_history(&w, &keys), None);
}

#[test]
fn a_window_reopened_before_the_call_goes_out_keeps_the_histories_of_its_tabs() {
    let mut w = World::new();
    let window = w.open();
    let other = w.open();
    let blank = w.active(&other);
    for name in ["one", "two", "three"] {
        w.open_tab(&other, &format!("https://{name}.example/"));
    }
    w.act(Action::CloseWindow { window: other });
    let keys = cleared_by(&w.state, Some(&window));
    assert_eq!(keys.len(), 4);
    w.act(Action::ReopenClosed { window: None });
    clear(&mut w, &window);
    assert_eq!(sent(&w.state, &keys), [blank.to_string()]);
    assert_eq!(first_lost_history(&w, &keys), None);
}

#[test]
fn what_the_clear_leaves_listed_can_still_be_reopened_with_its_history() {
    let mut w = World::new();
    let window = w.open();
    let deleted = w.open_tab(&window, "https://deleted.example/");
    let group = w
        .act(Action::CreateGroup {
            tabs: vec![deleted.clone()],
            name: "Group".into(),
        })
        .group
        .expect("a group");
    w.act(Action::DeleteGroup { group });
    let closed = w.open_tab(&window, "https://closed.example/");
    w.close(&[&closed]);
    let mut keys = clear(&mut w, &window);
    keys.push((w.default_profile(), deleted.to_string()));
    assert_eq!(sent(&w.state, &keys), [closed.to_string()]);
}

fn clear_unpinned(w: &mut World, window: &WindowId) {
    w.act(Action::ClearUnpinned {
        window: window.clone(),
    });
}

fn undo_clear(w: &mut World, window: &WindowId) -> bool {
    let window = window.clone();
    w.try_act(Action::UndoClear { window }).is_ok()
}

#[test]
fn clearing_the_list_after_a_bulk_clear_names_the_tabs_undo_can_no_longer_bring_back() {
    let mut w = World::new();
    let window = w.open();
    let tabs = ["one", "two"].map(|name| w.open_tab(&window, &format!("https://{name}.example/")));
    w.open_tab(&window, "https://on-screen.example/");
    clear_unpinned(&mut w, &window);
    let keys = clear(&mut w, &window);
    assert!(!can_undo_clear(&w.state, &window));
    let sent = sent(&w.state, &keys);
    for tab in &tabs {
        assert!(sent.contains(&tab.to_string()), "{tab} isn't in {sent:?}");
    }
    assert!(!undo_clear(&mut w, &window));
}

#[test]
fn a_bulk_clear_alone_names_nothing_though_the_window_changed() {
    let mut w = World::new();
    let window = w.open();
    let tab = w.open_tab(&window, "https://one.example/");
    w.open_tab(&window, "https://on-screen.example/");
    clear_unpinned(&mut w, &window);
    let keys = cleared_by(&w.state, Some(&window));
    assert!(keys.iter().any(|(_, key)| *key == tab.to_string()));
    w.open_tab(&window, "https://later.example/");
    assert!(!can_undo_clear(&w.state, &window));
    assert_eq!(sent(&w.state, &keys), Vec::<String>::new());
}

#[test]
fn clearing_one_list_keeps_what_undo_brings_back_in_the_other_window() {
    let mut w = World::new();
    let home = w.open();
    let work = w.create_profile("Work");
    let away = w
        .act(Action::OpenWindow {
            kind: ardia_state::windows::WindowKind::Main,
            profile: Some(work),
            url: Some("https://away.example/".into()),
            frame: None,
        })
        .window
        .expect("a window");
    let kept = w.open_tab(&home, "https://kept.example/");
    let gone = w.open_tab(&away, "https://gone.example/");
    for window in [&home, &away] {
        w.open_tab(window, "https://on-screen.example/");
    }
    clear_unpinned(&mut w, &home);
    clear_unpinned(&mut w, &away);
    let mut keys = cleared_by(&w.state, Some(&home));
    assert!(keys.iter().any(|(_, key)| *key == kept.to_string()));
    keys.extend(clear(&mut w, &away));
    let sent = sent(&w.state, &keys);
    assert!(sent.contains(&gone.to_string()), "{gone} isn't in {sent:?}");
    assert!(!sent.contains(&kept.to_string()), "{kept} is in {sent:?}");
    assert_eq!(first_lost_history(&w, &keys), None);
    assert!(undo_clear(&mut w, &home) && !undo_clear(&mut w, &away));
    assert_eq!(
        w.state.tabs[&kept].page.pending_restore(),
        Some(kept.as_str())
    );
}

#[test]
fn a_private_window_names_nothing() {
    let mut w = World::new();
    w.open();
    let private = w
        .act(Action::OpenWindow {
            kind: ardia_state::windows::WindowKind::Incognito,
            profile: None,
            url: Some("https://start.example/".into()),
            frame: None,
        })
        .window
        .expect("a window");
    let tab = w.open_tab(&private, "https://secret.example/");
    w.close(&[&tab]);
    assert_eq!(clear(&mut w, &private), HistoryKeys::new());
}
