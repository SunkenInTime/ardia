use super::*;
use crate::tab_lifecycle::tests::World;

fn spec_muted(world: &World, tab: &TabId) -> bool {
    let state = world.app.store().snapshot();
    world
        .app
        .webkit_spec(&state, tab)
        .expect("a page spec")
        .muted
}

#[test]
fn a_webkit_page_opens_muted_when_its_tab_or_its_site_is_muted() {
    let world = World::new(2);
    let (site_tab, own_tab) = (world.hidden[0].clone(), world.hidden[1].clone());
    assert!(!spec_muted(&world, &site_tab));
    world
        .app
        .dispatch_action(Action::SetSiteMuted {
            tab: site_tab.clone(),
            muted: true,
        })
        .expect("the site mutes");
    world
        .app
        .dispatch_action(Action::SetMuted {
            tab: own_tab.clone(),
            muted: true,
        })
        .expect("the tab mutes");
    assert!(spec_muted(&world, &site_tab));
    assert!(spec_muted(&world, &own_tab));
    assert!(!spec_muted(&world, &world.front));
}

fn navigate(world: &World, tab: &TabId, url: &str) {
    world
        .app
        .dispatch_action(Action::Navigate {
            tab: tab.clone(),
            input: url.to_owned(),
        })
        .expect("the tab navigates");
}

#[test]
fn a_webkit_page_takes_the_site_mute_of_the_address_it_opens() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::new(2);
    let (loud, quiet) = (world.hidden[0].clone(), world.hidden[1].clone());
    world
        .app
        .dispatch_action(Action::SetSiteMuted {
            tab: loud.clone(),
            muted: true,
        })
        .expect("the site mutes");

    navigate(&world, &loud, "https://elsewhere.example/");
    let state = world.app.store().snapshot();
    let listed = state.tab(loud.as_str()).expect("the tab");
    assert_eq!(listed.url, "https://hidden-0.example/");
    assert_eq!(
        listed.live.navigation.as_deref(),
        Some("https://elsewhere.example/")
    );
    assert!(!spec_muted(&world, &loud));

    navigate(&world, &quiet, "https://www.hidden-0.example/watch");
    assert!(spec_muted(&world, &quiet));

    world
        .app
        .dispatch_action(Action::SetMuted {
            tab: loud.clone(),
            muted: true,
        })
        .expect("the tab mutes");
    assert!(spec_muted(&world, &loud));
}

fn reconciled_mute(world: &World, tab: &TabId, applied: bool) -> Option<bool> {
    let state = world.app.store().snapshot();
    webkit_mute_change(
        &state,
        state.tab(tab.as_str()).expect("the tab"),
        Some(applied),
    )
}

#[test]
fn reconciling_a_page_opened_onto_a_muted_host_keeps_its_opening_mute() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::new(2);
    let (loud, roaming) = (world.hidden[0].clone(), world.hidden[1].clone());
    world
        .app
        .dispatch_action(Action::SetSiteMuted {
            tab: loud,
            muted: true,
        })
        .expect("the site mutes");
    world
        .app
        .dispatch_action(Action::SleepTabs {
            tabs: vec![roaming.clone()],
        })
        .expect("the tab sleeps");

    navigate(&world, &roaming, "https://hidden-0.example/live");
    let opened = spec_muted(&world, &roaming);
    assert!(opened);
    assert_eq!(reconciled_mute(&world, &roaming, opened), None);

    world
        .app
        .dispatch_action(Action::UpdatePage {
            tab: roaming.clone(),
            update: ardia_state::actions::PageUpdate {
                url: Some("https://hidden-0.example/live".into()),
                ..Default::default()
            },
        })
        .expect("the page commits");
    assert_eq!(reconciled_mute(&world, &roaming, opened), None);
}

fn commit(world: &World, tab: &TabId, url: &str) {
    world
        .app
        .dispatch_action(Action::UpdatePage {
            tab: tab.clone(),
            update: ardia_state::actions::PageUpdate {
                url: Some(url.to_owned()),
                ..Default::default()
            },
        })
        .expect("the page commits");
}

#[test]
fn a_site_muted_page_stays_muted_until_its_navigation_to_an_unmuted_host_commits() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let world = World::new(1);
    let playing = world.hidden[0].clone();
    world
        .app
        .dispatch_action(Action::SetSiteMuted {
            tab: playing.clone(),
            muted: true,
        })
        .expect("the site mutes");
    assert_eq!(reconciled_mute(&world, &playing, true), None);

    navigate(&world, &playing, "https://elsewhere.example/");
    assert_eq!(reconciled_mute(&world, &playing, true), None);
    assert!(!spec_muted(&world, &playing));

    commit(&world, &playing, "https://elsewhere.example/");
    assert_eq!(reconciled_mute(&world, &playing, true), Some(false));
}

#[test]
fn closed_tabs_are_pruned_from_webkit_side_maps() {
    let world = World::new(1);
    let open = world.front.clone();
    let closed = TabId::from("closed-webkit-tab");
    let leaving = |tab: &TabId| {
        world.app.hold_pages_left(
            tab,
            vec![(PageEngine::Chromium, "https://left.example/".into())],
            false,
        )
    };
    drop(leaving(&open));
    let _moves = (leaving(&open), leaving(&closed));
    {
        let mut bridge = world.app.bridge.lock();
        let book = &mut bridge.webkit;
        book.switching.insert(open.clone());
        book.switching.insert(closed.clone());
        book.moving.insert(closed.clone());
        book.reported_urls
            .insert(open.clone(), "https://open.example/".into());
        book.reported_urls
            .insert(closed.clone(), "https://closed.example/".into());
        book.webkit_sites
            .insert(closed.clone(), "closed.example".into());
        book.real_can_go_back.insert(closed.clone(), true);
        book.cooling.insert(closed.clone());
    }
    let state = world.app.store().snapshot();
    {
        let mut bridge = world.app.bridge.lock();
        retain_open_webkit_tabs(&mut bridge.webkit, &state);
        assert!(bridge.webkit.switching.contains(&open));
        assert!(!bridge.webkit.switching.contains(&closed));
        assert!(!bridge.webkit.moving.contains(&closed));
        assert!(bridge.webkit.reported_urls.contains_key(&open));
        assert!(!bridge.webkit.reported_urls.contains_key(&closed));
        assert!(!bridge.webkit.webkit_sites.contains_key(&closed));
        assert!(!bridge.webkit.real_can_go_back.contains_key(&closed));
        assert!(!bridge.webkit.cooling.contains(&closed));
        let left: Vec<_> = bridge.webkit.left_pages.iter().map(|l| &l.tab).collect();
        assert_eq!(
            left,
            [&open],
            "a closed tab's move and a dropped one are gone"
        );
    }
}
