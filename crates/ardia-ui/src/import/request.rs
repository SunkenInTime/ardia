use gpui::App;

use super::ImportWindowOpen;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreferredSource {
    pub id: String,
    pub name: String,
}

impl gpui::Global for PreferredSource {}

pub fn request_source(browser_id: &str, name: &str, cx: &mut App) {
    cx.set_global(PreferredSource {
        id: browser_id.to_owned(),
        name: name.to_owned(),
    });
}

pub(super) fn take_preferred_source(cx: &mut App) -> Option<PreferredSource> {
    let wanted = cx.try_global::<PreferredSource>().cloned()?;
    cx.remove_global::<PreferredSource>();
    Some(wanted)
}

pub fn drop_untaken_request(cx: &mut App) {
    if take_preferred_source(cx).is_some() {
        cx.set_global(ImportWindowOpen(false));
    }
}
