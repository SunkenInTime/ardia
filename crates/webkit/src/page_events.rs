use serde_json::Value;
use state::TabId;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, PartialEq)]
pub enum PageEvent {
    ExternalApp(Value),
    PopupBlocked {
        id: String,
        url: String,
        origin: String,
    },
    Security(Value),
}

fn securities() -> &'static Mutex<HashMap<TabId, Value>> {
    static MAP: OnceLock<Mutex<HashMap<TabId, Value>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn security(tab: &TabId) -> Option<Value> {
    securities().lock().ok()?.get(tab).cloned()
}

pub fn remember_security(tab: &TabId, value: Value) {
    if let Ok(mut map) = securities().lock() {
        map.insert(tab.clone(), value);
    }
}

pub fn forget_security(tab: &TabId) {
    if let Ok(mut map) = securities().lock() {
        map.remove(tab);
    }
}
