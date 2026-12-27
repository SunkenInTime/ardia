use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ardia_engine::mock::MockCall;
use ardia_engine::{BrowserEngine, EngineTabId};
use ardia_state::TabId;
use ardia_state::actions::Action;
use ardia_state::settings::SettingsPatch;
use ardia_state::windows::WindowKind;
use serde_json::{Value, json};

use crate::common::{Harness, poll_until};

const PAGE: &str = "https://page.example/";
const LINK: &str = "https://link.example/";
const EARLIER: &str = "https://page.example/earlier";

fn service_args(h: &Harness, wanted: &str) -> Vec<Value> {
    h.engine
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            MockCall::Service { name, args, .. } if name == wanted => Some(args),
            _ => None,
        })
        .collect()
}

fn tags_of(h: &Harness, page: EngineTabId) -> Vec<Value> {
    let session = h.engine.tab_info(page).expect("the page").tab_id;
    assert!(session > 0, "the page has its number");
    service_args(h, "ac_tab_restore_tag")
        .into_iter()
        .filter(|args| args["tab"] == json!(session))
        .map(|args| args["key"].clone())
        .collect()
}

fn keep_tagged_histories(h: &Harness) {
    let tagged = Arc::new(Mutex::new(HashSet::new()));
    let kept = tagged.clone();
    h.engine
        .set_service_handler("ac_tab_restore_tag", move |_, args| {
            tagged.lock().unwrap().insert(args["key"].to_string());
            Ok(json!({ "ok": true }))
        });
    h.engine
        .set_service_handler("ac_tab_restore_take", move |_, args| {
            let found = kept.lock().unwrap().contains(&args["key"].to_string());
            Ok(json!({ "state": found.then(|| json!([EARLIER, PAGE]).to_string()) }))
        });
}

fn duplicate(h: &Harness, tab: &TabId) -> TabId {
    h.act(Action::DuplicateTab {
        tab: tab.clone(),
        background: false,
    })
    .tab
    .expect("the copy")
}

#[test]
fn a_duplicated_tab_reopens_with_its_own_history() {
    let _scope = ardia_app::control_scope::ControlScope::isolated();
    let h = Harness::new("restore-tag-copy");
    keep_tagged_histories(&h);
    let original = h.open_active(PAGE);
    let copy = duplicate(&h, &original);
    assert_eq!(tags_of(&h, h.live(&original)), [json!(original.as_str())]);
    assert_eq!(tags_of(&h, h.live(&copy)), [json!(copy.as_str())]);
    h.act(Action::CloseTabs {
        tabs: vec![copy.clone()],
        last_closes_window: false,
    });
    h.app.run_command("reopenClosedTab", None).unwrap();
    h.pump();
    let asked: Vec<Value> = service_args(&h, "ac_tab_restore_take")
        .into_iter()
        .map(|args| args["key"].clone())
        .collect();
    assert_eq!(asked, [json!(copy.as_str())]);
    let reopened = h.active(&h.window());
    assert!(reopened != original && reopened != copy);
    let pages: Vec<String> = h
        .engine
        .navigation_entries(h.live(&reopened))
        .unwrap()
        .into_iter()
        .map(|entry| entry.url)
        .collect();
    assert_eq!(pages, [EARLIER, PAGE]);
    assert!(h.state().tabs[&reopened].live.can_go_back);
}

#[test]
fn a_page_opened_by_a_link_is_tagged_wherever_it_opens() {
    let _scope = ardia_app::control_scope::ControlScope::isolated();
    for (opens_in, disposition) in [
        ("tab", "foreground_tab"),
        ("tab", "background_tab"),
        ("peek", "foreground_tab"),
        ("littleArdia", "foreground_tab"),
    ] {
        let case = format!("{disposition} link, links open in {opens_in}");
        let h = Harness::new("restore-tag-link");
        h.settings(SettingsPatch::new().set("newTabLinksOpenIn", opens_in));
        let opener = h.live(&h.open_active(PAGE));
        let window = h.app.engine_window(&h.window()).expect("the window");
        ardia_app::peek_links::note_mouse_up(0, Instant::now());
        h.engine
            .simulate_page_message(
                opener,
                "newTabLink",
                &json!({ "url": LINK }).to_string(),
                "",
                true,
            )
            .expect("the page notes the clicked link");
        let page = h
            .engine
            .simulate_link_tab(window, opener, disposition)
            .expect("the link's page");
        h.engine.set_page(page, LINK, false).unwrap();
        let listed = || {
            let state = h.state();
            let mut tabs = state.tabs.values();
            tabs.find(|tab| h.app.engine_tab(&tab.id) == Some(page))
                .cloned()
        };
        let shown = poll_until(|| {
            h.pump();
            listed().is_some()
        });
        assert!(shown, "{case}: the page has a tab");
        let (state, listed) = (h.state(), listed().expect("the tab"));
        assert_eq!(listed.live.peek, opens_in == "peek", "{case}");
        let little = state
            .window(listed.window_id.as_str())
            .is_some_and(|window| window.kind == WindowKind::LittleArdia);
        assert_eq!(little, opens_in == "littleArdia", "{case}");
        assert_eq!(tags_of(&h, page), [json!(listed.id.as_str())], "{case}");
    }
}

#[test]
fn a_page_still_opening_is_tagged_once_it_has_its_number() {
    let _scope = ardia_app::control_scope::ControlScope::isolated();
    let h = Harness::new("restore-tag-opening");
    h.open_active(PAGE);
    let before = service_args(&h, "ac_tab_restore_tag").len();
    h.engine.defer_tab_opens(true);
    let tab = h.open_active(LINK);
    let page = h.live(&tab);
    assert_eq!(service_args(&h, "ac_tab_restore_tag").len(), before);
    h.engine.finish_tab_open(page);
    h.pump();
    assert_eq!(tags_of(&h, page), [json!(tab.as_str())]);
    assert_eq!(service_args(&h, "ac_tab_restore_tag").len(), before + 1);
}

#[test]
fn a_private_page_is_never_tagged() {
    let _scope = ardia_app::control_scope::ControlScope::isolated();
    let h = Harness::new("restore-tag-private");
    h.app.run_command("newIncognitoWindow", None).unwrap();
    h.pump();
    let before = service_args(&h, "ac_tab_restore_tag").len();
    let private = h.window_of(WindowKind::Incognito);
    let opener = h.open(&private, PAGE);
    duplicate(&h, &opener);
    let window = h.app.engine_window(&private).expect("the private window");
    let page = h
        .engine
        .simulate_link_tab(window, h.live(&opener), "foreground_tab")
        .expect("the link's page");
    h.engine.set_page(page, LINK, false).unwrap();
    h.pump();
    assert!(
        h.state()
            .tabs
            .values()
            .any(|tab| tab.is_incognito() && h.app.engine_tab(&tab.id) == Some(page))
    );
    assert_eq!(service_args(&h, "ac_tab_restore_tag").len(), before);
}
