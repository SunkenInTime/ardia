use crate::common::{World, check_invariants};
use ardia_state::actions::Action;
use ardia_state::ids::{ProfileId, TabId, WindowId};
use ardia_state::model::TabPin;
use ardia_state::windows::WindowKind;

fn open_in(w: &mut World, profile: &ProfileId, url: &str) -> WindowId {
    let opened = w.act(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(profile.clone()),
        url: None,
        frame: None,
    });
    let window = opened.window.expect("a window");
    w.open_tab(&window, url);
    window
}

fn switch(w: &mut World, window: &WindowId, to: &ProfileId) {
    w.act(Action::SwitchProfile {
        window: window.clone(),
        profile: to.clone(),
    });
}

fn show_only_a_pin(w: &mut World, window: &WindowId, profile: &ProfileId, url: &str) {
    switch(w, window, profile);
    let pin = w.open_tab(window, url);
    w.set_pin(&pin, Some(TabPin::Row));
    let regular: Vec<TabId> = w
        .state
        .tabs
        .values()
        .filter(|t| t.window_id == *window && t.profile_id == *profile && !t.is_pinned())
        .map(|t| t.id.clone())
        .collect();
    w.close(&regular.iter().collect::<Vec<_>>());
    assert_eq!(w.state.windows[window].profile_id, *profile);
}

fn close_window(w: &mut World, window: WindowId) {
    w.act(Action::CloseWindow { window });
}

fn delete(w: &mut World, profile: &ProfileId) {
    w.act(Action::DeleteProfile {
        profile: profile.clone(),
    });
}

#[test]
fn a_closed_window_with_only_pins_of_a_deleted_profile_shows_the_profile_of_its_tabs() {
    let mut w = World::new();
    let home = w.default_profile();
    open_in(&mut w, &home, "https://home.test/");
    let kept = w.create_profile("Kept");
    let gone = w.create_profile("Gone");
    let window = open_in(&mut w, &kept, "https://kept.test/");
    show_only_a_pin(&mut w, &window, &gone, "https://pin.test/");
    close_window(&mut w, window);
    let entry = w.state.closed.windows.last().expect("a closed window");
    assert_eq!(entry.window.profile_id.as_ref(), Some(&gone));
    assert!(entry.tabs.iter().all(|t| t.snapshot.profile_id == kept));

    delete(&mut w, &gone);

    let entry = w.state.closed.windows.last().expect("a closed window");
    assert_eq!(entry.window.profile_id.as_ref(), Some(&kept));
    let back = w.act(Action::ReopenClosed { window: None });
    let back = back.window.expect("the window is back");
    assert_eq!(w.state.windows[&back].profile_id, kept);
    assert_eq!(w.active_url(&back), "https://kept.test/");
    check_invariants(&w.state);
}

#[test]
fn a_closed_window_left_with_several_profiles_shows_the_one_shown_last() {
    for last_is_first in [false, true] {
        let mut w = World::new();
        let home = w.default_profile();
        open_in(&mut w, &home, "https://home.test/");
        let one = w.create_profile("One");
        let two = w.create_profile("Two");
        let gone = w.create_profile("Gone");
        let window = open_in(&mut w, &one, "https://one.test/");
        switch(&mut w, &window, &two);
        w.open_tab(&window, "https://two.test/");
        if last_is_first {
            switch(&mut w, &window, &one);
        }
        show_only_a_pin(&mut w, &window, &gone, "https://pin.test/");
        close_window(&mut w, window);

        delete(&mut w, &gone);

        let shown = if last_is_first { &one } else { &two };
        let entry = w.state.closed.windows.last().expect("a closed window");
        assert_eq!(entry.window.profile_id.as_ref(), Some(shown));
        check_invariants(&w.state);
    }
}

#[test]
fn deleting_a_profile_leaves_a_last_window_with_only_pins_of_another_one_alone() {
    let mut w = World::new();
    let home = w.default_profile();
    let gone = w.create_profile("Gone");
    let window = open_in(&mut w, &home, "https://closed.test/");
    show_only_a_pin(&mut w, &window, &home, "https://pin.test/");
    close_window(&mut w, window);
    let before = w.state.closed.windows.clone();
    let entry = before.last().expect("the last window");
    assert!(entry.last_window && entry.tabs.is_empty());

    delete(&mut w, &gone);

    assert_eq!(w.state.closed.windows, before);
    let back = w.act(Action::OpenLastWindowOrNew);
    let back = back.window.expect("the window is back");
    assert_eq!(w.active_url(&back), "https://pin.test/");
    check_invariants(&w.state);
}

#[test]
fn deleting_a_profile_takes_the_last_window_with_only_its_pins_along() {
    let mut w = World::new();
    let gone = w.create_profile("Gone");
    let window = open_in(&mut w, &gone, "https://closed.test/");
    show_only_a_pin(&mut w, &window, &gone, "https://pin.test/");
    close_window(&mut w, window);
    let entry = w.state.closed.windows.last().expect("the last window");
    assert!(entry.last_window && entry.tabs.is_empty());

    delete(&mut w, &gone);

    assert!(w.state.closed.windows.is_empty());
    w.act(Action::OpenLastWindowOrNew);
    assert!(w.state.tabs.values().all(|t| t.url != "https://pin.test/"));
    check_invariants(&w.state);
}
