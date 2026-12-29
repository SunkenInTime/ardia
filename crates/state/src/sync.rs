use crate::json::{self, Fields};
use crate::model::Millis;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DOCUMENT_VERSION: u64 = 1;
pub const DATA_TYPES: [&str; 7] = [
    "bookmarks",
    "history",
    "tabs",
    "pinned",
    "passwords",
    "extensions",
    "settings",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileLink {
    pub sync_id: String,
    #[serde(default, deserialize_with = "json::lenient")]
    pub enabled: bool,
    #[serde(flatten)]
    pub extra: Fields,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncDoc {
    #[serde(default, deserialize_with = "json::lenient")]
    pub enabled: bool,
    #[serde(default, deserialize_with = "json::lenient")]
    pub folder: Option<String>,
    #[serde(default, deserialize_with = "json::lenient")]
    pub device_id: Option<String>,
    #[serde(default, deserialize_with = "json::lenient")]
    pub clock: Option<String>,
    #[serde(default, deserialize_with = "json::lenient")]
    pub types: IndexMap<String, bool>,
    #[serde(default, deserialize_with = "json::lenient")]
    pub profiles: IndexMap<String, ProfileLink>,
    #[serde(default, deserialize_with = "json::option_millis")]
    pub last_synced_at: Option<Millis>,
    #[serde(default, deserialize_with = "json::option_millis")]
    pub setup_at: Option<Millis>,
    #[serde(default, deserialize_with = "json::lenient")]
    pub joining: bool,
    #[serde(flatten)]
    pub extra: Fields,
}

impl Default for SyncDoc {
    fn default() -> Self {
        SyncDoc {
            enabled: false,
            folder: None,
            device_id: None,
            clock: None,
            types: DATA_TYPES.iter().map(|t| ((*t).to_owned(), true)).collect(),
            profiles: IndexMap::new(),
            last_synced_at: None,
            setup_at: None,
            joining: false,
            extra: Fields::new(),
        }
    }
}

impl SyncDoc {
    pub fn from_value(value: &Value) -> SyncDoc {
        let mut doc: SyncDoc = SyncDoc::deserialize(value).unwrap_or_default();
        doc.extra.shift_remove("v");
        for t in DATA_TYPES {
            doc.types.entry(t.to_owned()).or_insert(true);
        }
        doc
    }

    pub fn from_legacy_value(value: &Value) -> Self {
        let mut doc = Self::from_value(value);
        if let Some(types) = value.get("types").and_then(Value::as_object) {
            for (name, value) in types {
                if let Some(on) = value.as_bool() {
                    doc.types.insert(name.clone(), on);
                }
            }
        }
        if let Some(profiles) = value.get("profiles").and_then(Value::as_object) {
            doc.profiles = profiles
                .iter()
                .filter_map(|(name, value)| {
                    if value.get("enabled").is_some_and(|on| !on.is_boolean()) {
                        return None;
                    }
                    ProfileLink::deserialize(value)
                        .ok()
                        .map(|link| (name.clone(), link))
                })
                .collect();
        }
        doc
    }

    pub fn to_value(&self) -> Value {
        let mut out = Fields::new();
        out.insert("v".into(), DOCUMENT_VERSION.into());
        if let Ok(Value::Object(fields)) = serde_json::to_value(self) {
            out.extend(fields);
        }
        Value::Object(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn real_sync_documents_round_trip() {
        let raw = json!({"v": 1, "enabled": true, "folder": "/Users/me/Sync", "deviceId": "dev", "clock": "0mwwsalis.0000.dev",
            "types": {"bookmarks": true, "history": false}, "profiles": {"default": {"syncId": "s1", "enabled": true, "themeAdopting": true}},
            "lastSyncedAt": 1795651086229u64, "setupAt": 1795528130334u64, "joining": false, "seqs": {"app": 4}, "sends": {}, "tabCloses": {}});
        let doc = SyncDoc::from_value(&raw);
        assert!(doc.enabled);
        assert!(doc.types["bookmarks"] && !doc.types["history"] && doc.types["settings"]);
        assert!(doc.profiles["default"].enabled && !doc.profiles.contains_key("p-2"));
        let out = doc.to_value();
        assert_eq!(out["v"], json!(1));
        assert_eq!(out["seqs"], json!({"app": 4}));
        assert_eq!(out["profiles"]["default"]["themeAdopting"], json!(true));
        assert!(SyncDoc::from_value(&json!("garbage")).types.len() == DATA_TYPES.len());
    }
}
