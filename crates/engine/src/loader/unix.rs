use std::fs::Metadata;
use std::os::unix::fs::PermissionsExt;

pub(super) fn mode_of(metadata: &Metadata) -> Option<u32> {
    Some(metadata.permissions().mode())
}
