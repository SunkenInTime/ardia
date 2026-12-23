use ardia_state::TabId;
use serde_json::Value;

use crate::page;

pub use page::bridge::{forget_frames, frame_is_secure};

pub fn is_main_frame(tab: &TabId, key: &str) -> bool {
    page::bridge::frame_is_main(tab, key)
}

pub fn run(
    tab: &TabId,
    frame: Option<&str>,
    code: &str,
    done: Option<Box<dyn FnOnce(Option<Value>)>>,
) {
    page::bridge::run(tab, frame, code, done);
}

pub fn page_url(tab: &TabId) -> Option<String> {
    page::address(tab)
}

pub fn page_loading(tab: &TabId) -> bool {
    page::loading(tab)
}
