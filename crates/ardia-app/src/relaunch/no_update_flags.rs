#[derive(Default)]
pub(crate) struct UpdateFlags;

pub(crate) fn update_flags(_: &crate::coordinator::CoordinatorConfig) -> UpdateFlags {
    UpdateFlags
}
