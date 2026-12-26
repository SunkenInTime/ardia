use crate::import_readers::dia_tabs::DiaTabsResult;
use crate::import_run::ReadProfile;
use crate::import_run::read::{HeldKey, patience::Patience};
use ardia_ui::host_data::{ImportBrowserProfile, ImportPlan};
use std::path::Path;

pub fn dia_tabs_from_dia() -> Option<Result<DiaTabsResult, String>> {
    None
}

pub(crate) fn read_safari(
    _plan: &ImportPlan,
    _home: Option<&Path>,
    _patience: &Patience<'_>,
) -> Result<ReadProfile, String> {
    Err("Safari can only be imported on a Mac".into())
}

pub(crate) fn read_dia_sidebar(
    _plan: &ImportPlan,
    _profile: &ImportBrowserProfile,
    _key: &HeldKey,
    _asks: bool,
    _app_kinds: &[&str],
    _read: &mut ReadProfile,
    _patience: &Patience<'_>,
) {
}
