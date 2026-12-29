use crate::page_file::InspectorPanel;

pub fn print(_: &state::TabId) -> bool {
    false
}

pub fn show_inspector(_: &state::TabId, _: InspectorPanel) -> bool {
    false
}

pub fn web_archive(_: &state::TabId, _: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
    false
}

pub fn save(
    _: &state::TabId,
    _: std::path::PathBuf,
    _: String,
    _: Vec<u8>,
    _: Option<String>,
    saved: Box<dyn FnOnce(bool) + Send>,
) {
    saved(false);
}
