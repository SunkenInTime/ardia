use std::sync::Weak;

use ardia_webkit::host::{Host, PageHost};
use ardia_webkit::plugin_bridge::WebKitPlan;
use serde_json::Value;

use crate::coordinator::AppCoordinator;
use crate::webkit::host::{Adapter, capture};
use crate::webkit::notifications;

impl Host for Adapter {
    fn coordinator(&self) -> Option<std::sync::Arc<dyn PageHost>> {
        Some(notifications::coordinator()?)
    }
}

impl PageHost for AppCoordinator {
    fn capture(&self, profile: String, origin: String, id: u64) {
        capture(self, profile, origin, id);
    }
}

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "one_engine.rs")]
mod second;
pub(crate) use second::second_engine_ready;

pub(crate) const SECOND_ENGINE_FILLS_THE_WINDOW: bool = true;
pub(crate) const READS_SIGN_INS_WITHOUT_A_PAGE: bool =
    ardia_platform::OsKind::current().is_windows();

pub(crate) fn post_plugin_scripts(_: &Weak<AppCoordinator>, _: &str, _: WebKitPlan) {}

pub(crate) fn post_plugin_frame(_: &Weak<AppCoordinator>, _: &str, _: Value) {}

pub(crate) fn install_notification_responder(_: impl FnOnce() -> crate::notifications::Responder) {}

pub(crate) fn activate_on_click(_: &str) {}

impl ardia_webkit::site_sync::CookieObserver for AppCoordinator {}

pub(crate) fn carry_host_zoom(_: &ardia_state::BrowserState, _: &ardia_state::tabs::Tab, _: &str) {}

#[cfg(test)]
pub fn page_url(tab: &ardia_state::TabId) -> Option<String> {
    crate::race_lab::WEBKIT_PAGES.with(|pages| pages.borrow().get(tab).cloned())
}
