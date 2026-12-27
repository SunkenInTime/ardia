use gpui::{AnyElement, SharedString};

use super::cmd;
use crate::settings::SettingsWindowView;
use crate::settings::panes;

pub(super) struct MenuItem {
    pub(super) label: SharedString,
    pub(super) checked: bool,
    pub(super) command: String,
}

pub(super) fn menu_popup(
    view: &SettingsWindowView,
    (id, name): (&str, impl Into<SharedString>),
    label: impl Into<SharedString>,
    min_width: f32,
    items: Vec<MenuItem>,
) -> AnyElement {
    let items = items
        .into_iter()
        .map(|item| panes::PopupItem {
            value: None,
            label: item.label,
            checked: item.checked,
            verbatim: false,
            msgs: vec![cmd(item.command)],
        })
        .collect();
    panes::popup(view, (id, name), label, min_width, false, items)
}
