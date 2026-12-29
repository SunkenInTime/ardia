use serde_json::json;

use super::contributions::MAX_SCRIPTS;
use super::pillars::merged_with_runtime;
use super::scripts::{ScriptSet, parse_script, parse_style};

const SITE: &str = "https://example.com/*";

fn sites() -> Vec<String> {
    vec![SITE.to_owned()]
}

fn declared(id: &str) -> super::scripts::LiveScript {
    let mut script = parse_script(
        &json!({ "id": id, "matches": [SITE], "code": "1" }),
        Some(sites().as_slice()),
        id.into(),
    )
    .unwrap();
    script.runtime = false;
    script
}

fn registered(id: &str, code: &str) -> super::scripts::LiveScript {
    parse_script(
        &json!({ "id": id, "matches": [SITE], "code": code }),
        Some(sites().as_slice()),
        id.into(),
    )
    .unwrap()
}

#[test]
fn a_reread_keeps_runtime_entries_once_and_lets_them_replace_a_declared_id() {
    let mut current = ScriptSet::default();
    current.put_script(declared("page")).unwrap();
    current.put_script(registered("page", "2")).unwrap();
    current.put_script(registered("extra", "3")).unwrap();
    let style = parse_style(
        &json!({ "id": "look", "matches": [SITE], "css": "a{}" }),
        Some(sites().as_slice()),
        "look".into(),
    )
    .unwrap();
    current.put_style(style.clone()).unwrap();
    current.put_style(style).unwrap();

    let mut fresh = ScriptSet::default();
    fresh.put_script(declared("page")).unwrap();
    fresh.put_script(declared("other")).unwrap();
    let merged = merged_with_runtime(fresh, &current).unwrap();
    let ids: Vec<(&str, bool)> = merged
        .scripts
        .iter()
        .map(|script| (script.id.as_str(), script.runtime))
        .collect();
    assert_eq!(
        ids,
        vec![("other", false), ("page", true), ("extra", true)],
        "the runtime copy of page replaces the declared one instead of doubling it"
    );
    assert_eq!(merged.styles.len(), 1);
}

#[test]
fn a_reread_refuses_a_merge_that_breaks_the_script_cap() {
    let mut fresh = ScriptSet::default();
    for at in 0..MAX_SCRIPTS {
        fresh.put_script(declared(&format!("d{at}"))).unwrap();
    }
    let mut current = ScriptSet::default();
    current.put_script(registered("runtime", "1")).unwrap();
    assert!(merged_with_runtime(fresh.clone(), &current).is_err());
    let mut replacing = ScriptSet::default();
    replacing.put_script(registered("d0", "2")).unwrap();
    let merged = merged_with_runtime(fresh, &replacing).expect("a replacement fits");
    assert_eq!(merged.scripts.len(), MAX_SCRIPTS);
}
