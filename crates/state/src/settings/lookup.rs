use std::collections::HashMap;
use std::sync::LazyLock;

use super::{SETTINGS, SettingInfo, Settings};

static INFO_BY_KEY: LazyLock<HashMap<&'static str, &'static SettingInfo>> =
    LazyLock::new(|| SETTINGS.iter().map(|info| (info.key, info)).collect());

impl Settings {
    pub fn info(key: &str) -> Option<&'static SettingInfo> {
        INFO_BY_KEY.get(key).copied()
    }
}
