#[path = "../abi/direct.rs"]
pub(crate) mod direct;
#[path = "../launch/macos.rs"]
pub(crate) mod launch;
#[path = "../loader/macos.rs"]
pub(crate) mod loader;
#[path = "../types/macos.rs"]
mod native_types;
#[path = "../types/retained.rs"]
mod retained;
#[path = "../abi/macos.rs"]
mod sink;
#[path = "../wire_engine/macos.rs"]
pub(crate) mod wire;

#[path = "../macos/mod.rs"]
pub mod macos;

pub(crate) mod host {
    pub use super::macos;
}

pub(crate) mod services {
    pub(crate) use super::direct::*;
    pub(crate) use super::sink::*;
}

pub(crate) const XDG_ACTIVATION: bool = false;
pub(crate) const LINK_WITHOUT_FOCUS: crate::LinkActivation = crate::LinkActivation::Behind;

#[cfg(test)]
mod tests {
    use crate::{EngineEvent, LinkActivation};
    use serde_json::json;

    #[test]
    fn a_link_opened_in_the_background_stays_behind_and_any_other_takes_the_focus() {
        for (focus, expected) in [
            (json!(false), LinkActivation::Behind),
            (json!(true), LinkActivation::Normal),
            (json!(null), LinkActivation::Normal),
        ] {
            let message = json!({"event": "openUrls", "urls": ["https://a/"], "focus": focus});
            let event = crate::bridge_event::decode_bridge_event(&message.to_string());
            assert!(
                matches!(event, Some(EngineEvent::OpenUrls { activation, .. }) if activation == expected)
            );
        }
    }
}
