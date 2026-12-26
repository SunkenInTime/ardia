use std::path::{Path, PathBuf};
use std::time::Instant;

use ardia_state::settled::Settled;
use serde_json::Value;

pub fn start(data_dir: Option<&Path>, resources: Option<PathBuf>) {
    let _ = (data_dir, resources);
}

pub fn settings_changed(info: Value) {
    let _ = info;
}

pub fn is_filtering() -> bool {
    false
}

pub fn host_trusted(host: &str) -> bool {
    let _ = host;
    false
}

pub fn user_filters_text(text: String) {
    let _ = text;
}

pub fn state() -> Value {
    Value::Null
}

pub fn loads_waiting() -> usize {
    0
}

pub fn unfinished_saves() -> impl FnOnce(Instant) -> Settled + Send + 'static {
    |_| Settled::DONE
}
