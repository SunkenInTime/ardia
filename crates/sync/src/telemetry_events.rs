use serde_json::{Map, Value, json};
use state::BrowserState;

pub fn top_apps_counts(state: &BrowserState) -> Map<String, Value> {
    Map::from_iter([
        ("profile_count".to_owned(), json!(state.profiles.len())),
        (
            "sharing_profiles".to_owned(),
            json!(
                state
                    .profiles
                    .values()
                    .filter(|profile| profile.share_top_apps)
                    .count()
            ),
        ),
    ])
}

pub fn note_top_apps_sharing_synced(state: &BrowserState, path: &'static str, on: bool) {
    let mut props = top_apps_counts(state);
    props.insert("path".into(), json!(path));
    props.insert("on".into(), json!(on));
    telemetry::capture("top_apps_sharing_synced", props);
}
