use serde::{Deserialize, Serialize};

use crate::types::{EngineProfileId, EngineTabId, EngineWindowId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PopupBounds {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub width: Option<f64>,
    pub height: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TabOffer {
    pub id: String,
    pub url: String,
    pub foreground: bool,
    pub profile: String,
    pub profile_id: Option<EngineProfileId>,
    pub opener: Option<EngineTabId>,
    pub window: Option<EngineWindowId>,
    pub wants_window: bool,
    pub popup: Option<PopupBounds>,
    pub from_click: bool,
    pub target_window: Option<EngineWindowId>,
    pub before: Option<EngineTabId>,
}
