use std::fs::Metadata;

pub(super) fn identity(_meta: &Metadata) -> u64 {
    0
}
