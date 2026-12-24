use crate::page_file::InspectorPanel;

use crate::page::{open_developer_tools, print_page, save_page_as};

pub fn print(tab: &ardia_state::TabId) -> bool {
    print_page(tab)
}

pub fn show_inspector(tab: &ardia_state::TabId, _: InspectorPanel) -> bool {
    open_developer_tools(tab)
}

pub fn web_archive(tab: &ardia_state::TabId, _: Box<dyn FnOnce(Option<Vec<u8>>)>) -> bool {
    save_page_as(tab)
}

pub fn save(
    _: &ardia_state::TabId,
    _: std::path::PathBuf,
    _: String,
    _: Vec<u8>,
    _: Option<String>,
    saved: Box<dyn FnOnce(bool) + Send>,
) {
    saved(false);
}
