use ardia_ui::site::SiteAnswer;
use serde_json::json;

#[test]
fn webkit_external_app_answer_after_native_commit_before_queued_cleanup_neither_grants_nor_launches()
 {
    let world = crate::tab_lifecycle::tests::World::new(1);
    let tab = world.hidden[0].clone();
    let grant = (
        "webkit-race-profile".to_owned(),
        "https://page-a.example".to_owned(),
        "zoommtg".to_owned(),
    );
    let id = "wk-external-site-commit-race";
    crate::webkit::page::seed_external_ask_for_test(
        id,
        "zoommtg://zoom.us/join",
        grant.clone(),
        Some(tab.clone()),
        0x5005,
    );
    let request = json!({
        "id": id,
        "app": "Zoom",
        "title": "Open Zoom?",
        "remember": "Always allow https://page-a.example to open Zoom",
    });
    assert!(world.app.bridge.lock().prompts.external_app(&tab, &request));
    world.app.publish_prompts(&tab);
    assert!(
        world
            .app
            .site_page_for(&tab)
            .and_then(|page| page.external_app)
            .is_some()
    );
    crate::webkit::page::forget_external_asks(&tab);
    world.app.site_answer_for(
        tab.clone(),
        SiteAnswer::ExternalApp {
            id: id.into(),
            open: true,
            remember: true,
        },
    );
    assert!(!crate::webkit::page::has_external_grant_for_test(&grant));
    assert!(!crate::webkit::page::has_pending_external_for_test(id));
    assert!(
        world
            .app
            .site_page_for(&tab)
            .and_then(|page| page.external_app)
            .is_none()
    );
    world
        .app
        .drop_app_link_asks_of_left_document(Some(&tab), None);
    assert!(
        world
            .app
            .site_page_for(&tab)
            .and_then(|page| page.external_app)
            .is_none()
    );
}

#[test]
fn every_open_webkit_page_of_the_site_is_told() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let _offering = crate::race_lab::offer_webkit();
    let world = crate::tab_lifecycle::tests::World::new(3);
    let state = world.app.store().snapshot();
    let profile = state.engine_profile(&state.profile_order[0]);
    let mut there = world.hidden[..2].to_vec();
    for tab in &there {
        crate::race_lab::set_webkit_page_url(tab, Some("https://permission.example/inbox"));
    }
    crate::race_lab::set_webkit_page_url(&world.hidden[2], Some("https://other.example/"));
    let mut told = world
        .app
        .webkit_tabs_on(&profile, "https://permission.example");
    told.sort();
    there.sort();
    assert_eq!(told, there);
    assert!(
        world
            .app
            .webkit_tabs_on("Another", "https://permission.example")
            .is_empty()
    );
    let _ = crate::race_lab::take_webkit_permissions("https://permission.example");
    ardia_webkit::site_answers::note(
        &profile,
        "https://permission.example",
        ardia_webkit::site_answers::NOTIFICATIONS,
        Some(true),
    );
    world
        .app
        .webkit_answers_changed(&profile, "https://permission.example");
    let mut heard = crate::race_lab::take_webkit_permissions("https://permission.example");
    heard.sort();
    let all: Vec<_> = there
        .iter()
        .map(|tab| (tab.clone(), "granted".to_owned()))
        .collect();
    assert_eq!(heard, all);
    for tab in &world.hidden {
        crate::race_lab::set_webkit_page_url(tab, None);
    }
}
