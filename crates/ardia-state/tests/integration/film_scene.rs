use crate::common::{check_invariants, reloaded};
use ardia_state::persistence::session::{LoadOptions, session_from_doc};
use ardia_state::state::BrowserState;
use serde_json::Value;
use std::collections::BTreeSet;

const SCENE: &str = include_str!("../fixtures/film-scene.json");

fn ids(scene: &Value, kind: &str) -> BTreeSet<String> {
    let rows = scene[kind].as_array().expect(kind).iter();
    rows.map(|row| row["id"].as_str().expect("an id").to_owned())
        .collect()
}

#[test]
fn a_scene_that_film_windows_accepts_keeps_every_row_when_ardia_loads_it() {
    let scene: Value = serde_json::from_str(SCENE).expect("the scene is JSON");
    let doc = scene.as_object().expect("an object").clone();
    let (data, dropped) = session_from_doc(doc, LoadOptions::default());
    assert_eq!(dropped, 0);
    let state = BrowserState::from_session(data, 1);
    check_invariants(&state);
    let names = |ids: Vec<String>| ids.into_iter().collect::<BTreeSet<_>>();
    assert_eq!(
        names(state.windows.keys().map(ToString::to_string).collect()),
        ids(&scene, "windows")
    );
    assert!(
        ids(&scene, "tabs").is_subset(&names(state.tabs.keys().map(ToString::to_string).collect()))
    );
    let folder = &state.groups["g-travel"];
    let inside: Vec<_> = folder.tab_ids.iter().map(ToString::to_string).collect();
    assert_eq!(serde_json::json!(inside), scene["groups"][0]["tabIds"]);
    let panes = &state.splits["s-pair"].tab_ids();
    assert_eq!(serde_json::json!(panes), scene["groups"][0]["tabIds"]);
    assert_eq!(state.splits.len(), 1);
    assert_eq!(state.profiles.len(), 2);
    assert!(state.settings.share_tabs_across_windows);
    check_invariants(&reloaded(&state, 2));
}
