use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;
use state::settings::Settings;

use crate::control_ops::kit::bad;
use crate::ipc::ControlError;

static SETTING_ROWS: LazyLock<Vec<Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../setting_schemas.json")).unwrap_or_default()
});

static ROW_BY_KEY: LazyLock<HashMap<&'static str, &'static Value>> = LazyLock::new(|| {
    SETTING_ROWS
        .iter()
        .filter_map(|row| Some((row["key"].as_str()?, row)))
        .collect()
});

static KNOWN_KEYS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    setting_keys()
        .filter(|key| Settings::info(key).is_some())
        .collect()
});

pub(super) fn setting_row(key: &str) -> Option<&'static Value> {
    #[cfg(test)]
    tests::ROW_LOOKUPS.with(|lookups| lookups.set(lookups.get() + 1));
    ROW_BY_KEY.get(key).copied()
}

pub(super) fn setting_keys() -> impl Iterator<Item = &'static str> {
    SETTING_ROWS.iter().filter_map(|row| row["key"].as_str())
}

pub(super) fn is_setting(key: &str) -> bool {
    setting_row(key).is_some() && Settings::info(key).is_some()
}

pub(super) fn known_setting_keys() -> &'static [&'static str] {
    &KNOWN_KEYS
}

pub(super) fn value_of(settings: &Settings, key: &str) -> Value {
    settings.get(key).unwrap_or(Value::Null)
}

pub(super) fn read(settings: &Settings, keys: Option<&[Value]>) -> Result<Value, ControlError> {
    let Some(keys) = keys else {
        let mut fields = settings.to_fields();
        return Ok(known_setting_keys()
            .iter()
            .map(|&key| (key.to_owned(), fields.remove(key).unwrap_or(Value::Null)))
            .collect());
    };
    let keys: Vec<&str> = keys.iter().filter_map(Value::as_str).collect();
    let unknown: Vec<&str> = keys
        .iter()
        .copied()
        .filter(|key| !is_setting(key))
        .collect();
    if !unknown.is_empty() {
        return Err(bad(format!("Not settings: {}.", unknown.join(", "))));
    }
    Ok(keys
        .into_iter()
        .map(|key| (key.to_owned(), value_of(settings, key)))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde_json::json;

    use super::*;

    thread_local! {
        pub(super) static ROW_LOOKUPS: Cell<usize> = const { Cell::new(0) };
    }

    fn lookups_of(read: impl FnOnce()) -> usize {
        let before = ROW_LOOKUPS.with(Cell::get);
        read();
        ROW_LOOKUPS.with(Cell::get) - before
    }

    fn changed() -> Settings {
        let mut settings = Settings::default();
        settings.set("interfaceStyle", &json!("classic")).unwrap();
        settings.set("sidebarWidth", &json!(301)).unwrap();
        settings.extra.insert("fromTheFuture".into(), json!(1));
        settings
    }

    #[test]
    fn reading_every_setting_looks_no_key_up_one_by_one() {
        let settings = changed();
        assert_eq!(lookups_of(|| drop(read(&settings, None))), 0);
        let two = [json!("interfaceStyle"), json!("sidebarWidth")];
        assert_eq!(lookups_of(|| drop(read(&settings, Some(&two)))), 2);
    }

    #[test]
    fn reading_every_setting_answers_what_reading_each_key_does_in_schema_order() {
        let settings = changed();
        let all = read(&settings, None).unwrap();
        let listed: Vec<Value> = setting_keys()
            .filter(|key| Settings::info(key).is_some())
            .map(Value::from)
            .collect();
        assert!(listed.len() >= 130);
        assert_eq!(
            all.to_string(),
            read(&settings, Some(&listed)).unwrap().to_string()
        );
        assert_eq!(all["interfaceStyle"], "classic");
        assert!(all.get("fromTheFuture").is_none());
    }

    #[test]
    fn an_unknown_key_is_refused_by_name() {
        let problem = read(
            &changed(),
            Some(&[json!("sidebarWidth"), json!("nope"), json!("fromTheFuture")]),
        )
        .unwrap_err();
        assert_eq!(problem.code, "bad_request");
        assert_eq!(problem.message, "Not settings: nope, fromTheFuture.");
    }
}
