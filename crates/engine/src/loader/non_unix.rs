use std::fs::Metadata;

pub(super) fn mode_of(_: &Metadata) -> Option<u32> {
    None
}
