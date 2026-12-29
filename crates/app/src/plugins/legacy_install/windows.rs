use std::path::Path;

use super::LegacyInstall;

pub(super) struct Root;

pub(super) fn open_root(_entry: &LegacyInstall) -> Option<Root> {
    None
}
pub(super) fn open_lock(_root: &Root) -> Option<std::fs::File> {
    None
}
pub(super) fn read_pointer(_root: &Root, _name: &str) -> Option<String> {
    None
}
pub(super) fn swap_pointer(_root: &Root, _name: &str, _target: &Path) -> bool {
    false
}
pub(super) fn has_owned_launcher(_root: &Root, _version: &str, _program: &str) -> bool {
    false
}
pub(super) fn list_entries(_root: &Root) -> Vec<String> {
    Vec::new()
}
pub(super) fn is_leased(_root: &Root, _version: &str) -> bool {
    false
}
pub(super) fn trash_version(_root: &Root, _name: &str) {}
