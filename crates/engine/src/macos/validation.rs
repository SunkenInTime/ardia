use std::ffi::CString;

use serde_json::Value;

use super::{EngineLibrary, abi, ffi, take_text};

pub const SLEEP_IF_UNUSED_SELECTOR: &str = "sleepIfUnused";

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct ClassCheck {
    pub missing: Vec<String>,
    pub foreign: Vec<String>,
    #[serde(default)]
    pub optional: Vec<String>,
}

impl ClassCheck {
    pub fn is_clean(&self) -> bool {
        self.missing.is_empty() && self.foreign.is_empty()
    }

    pub fn sleeps_unused_natively(&self) -> bool {
        self.optional
            .iter()
            .any(|name| name == SLEEP_IF_UNUSED_SELECTOR)
    }
}

pub fn parse_class_check(text: Option<&str>) -> Result<ClassCheck, String> {
    let text = text.ok_or_else(|| "class check returned no response".to_owned())?;
    let value: Value = serde_json::from_str(text)
        .map_err(|error| format!("class check returned invalid JSON: {error}"))?;
    if !value.is_object() {
        return Err("class check returned non-object JSON".to_owned());
    }
    serde_json::from_value(value)
        .map_err(|error| format!("class check returned invalid JSON: {error}"))
}

pub fn class_check(library: Option<&EngineLibrary>) -> Result<ClassCheck, String> {
    let image = library
        .and_then(|library| CString::new(library.path().as_os_str().as_encoded_bytes()).ok());
    let text = take_text(unsafe {
        ffi::ardia_bridge_check_classes(
            image
                .as_ref()
                .map_or(std::ptr::null(), |path| path.as_ptr()),
        )
    });
    parse_class_check(text.as_deref())
}

pub fn missing_classes() -> Vec<String> {
    match class_check(None) {
        Ok(check) => check.missing,
        Err(error) => vec![error],
    }
}

pub(super) fn preflight(library: &'static EngineLibrary) -> Result<(), String> {
    if library.set_event_sink().is_none() {
        return Err(format!("it has no {}", abi::SET_EVENT_SINK_SYMBOL));
    }
    let check = class_check(Some(library))?;
    if !check.missing.is_empty() {
        return Err(format!("it doesn't define {}", check.missing.join(", ")));
    }
    if !check.foreign.is_empty() {
        return Err(format!(
            "{} come from another image",
            check.foreign.join(", ")
        ));
    }
    Ok(())
}
