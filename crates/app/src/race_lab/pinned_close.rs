use engine::EngineTabId;
use state::TabId;
use state::actions::Action;
use state::model::{PageKind, TabPin};
use state::settings::SettingsPatch;

use super::{Lab, LabOptions};

fn pinned_and_shown(lab: &Lab, pin: TabPin) -> (TabId, TabId) {
    let regular = lab.open(&format!("{}/", lab.origin("regular")));
    let tab = lab.open(&format!("{}/", lab.origin("pinned")));
    let _ = lab.app.dispatch_action(Action::SetPin {
        tab: tab.clone(),
        pin: Some(pin),
    });
    lab.activate(&tab);
    lab.settle();
    (tab, regular)
}

fn closes_its_page(lab: &Lab, tab: &TabId, before: EngineTabId) {
    lab.close(tab);
    lab.settle();
    let state = lab.state();
    let listed = state
        .tab(tab.as_str())
        .expect("the pin stays in the sidebar");
    assert!(listed.is_unloaded(), "the pin holds no page");
    assert!(
        !lab.engine.live_tabs().contains(&before),
        "the engine page closed"
    );
    assert_eq!(lab.app.engine_tab(tab), None, "nothing is bound to the pin");
    lab.activate(tab);
    lab.settle();
    let after = lab.app.engine_tab(tab).expect("going back loads the pin");
    assert_ne!(after, before, "going back loads a fresh page");
}

fn cmd_w_closes(pin: TabPin) {
    let lab = Lab::new(LabOptions::default());
    let (tab, _) = pinned_and_shown(&lab, pin);
    let before = lab.app.engine_tab(&tab).expect("the pin has a page");
    closes_its_page(&lab, &tab, before);
}

#[test]
fn cmd_w_on_a_shown_top_app_closes_its_page() {
    cmd_w_closes(TabPin::TILE);
}

#[test]
fn cmd_w_on_a_shown_pinned_row_closes_its_page() {
    cmd_w_closes(TabPin::Row);
}

#[test]
fn cmd_w_closes_a_top_app_even_where_the_retired_keep_running_setting_was_on() {
    let lab = Lab::new(LabOptions::default());
    let _ = lab.app.dispatch_action(Action::UpdateSettings {
        patch: SettingsPatch::new().set("keepTopAppsRunning", true),
        from_sync: false,
    });
    let (tab, _) = pinned_and_shown(&lab, TabPin::TILE);
    let before = lab.app.engine_tab(&tab).expect("the pin has a page");
    lab.close(&tab);
    lab.settle();
    let state = lab.state();
    assert_ne!(
        state
            .active_tab(lab.main_window().as_str())
            .map(|t| t.id.clone()),
        Some(tab.clone()),
        "the window moves off the Top App"
    );
    assert!(
        state.tab(tab.as_str()).is_some_and(|t| t.is_unloaded()),
        "the Top App holds no page"
    );
    assert!(
        !lab.engine.live_tabs().contains(&before),
        "the Top App's page closed instead of running on"
    );
}

fn audible_closes(pin: TabPin) {
    let lab = Lab::new(LabOptions::default());
    let (tab, _) = pinned_and_shown(&lab, pin);
    let before = lab.app.engine_tab(&tab).expect("the pin has a page");
    lab.engine
        .simulate_audio(before, true)
        .expect("the page plays");
    lab.settle();
    assert!(
        lab.state()
            .tab(tab.as_str())
            .is_some_and(|t| t.live.audible),
        "the pin is playing"
    );
    closes_its_page(&lab, &tab, before);
}

#[test]
fn cmd_w_closes_a_playing_top_app_instead_of_keeping_it_awake() {
    audible_closes(TabPin::TILE);
}

#[test]
fn cmd_w_closes_a_playing_pinned_row_instead_of_keeping_it_awake() {
    audible_closes(TabPin::Row);
}

#[test]
fn cmd_w_closes_a_pin_woken_from_sleep() {
    let lab = Lab::new(LabOptions::default());
    let (tab, regular) = pinned_and_shown(&lab, TabPin::Row);
    lab.activate(&regular);
    lab.settle();
    let _ = lab.app.dispatch_action(Action::SleepTabs {
        tabs: vec![tab.clone()],
    });
    lab.settle();
    assert!(
        lab.state()
            .tab(tab.as_str())
            .is_some_and(|t| t.page.kind == PageKind::Asleep),
        "Sleep Tab put the pin to sleep"
    );
    lab.activate(&tab);
    lab.settle();
    assert!(
        lab.state()
            .tab(tab.as_str())
            .is_some_and(|t| !t.page.is_asleep()),
        "showing the pin wakes it"
    );
    let before = lab.app.engine_tab(&tab).expect("the woken pin has a page");
    closes_its_page(&lab, &tab, before);
}
