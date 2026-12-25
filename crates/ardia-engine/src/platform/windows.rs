#[path = "../windows.rs"]
pub mod windows;

pub(crate) const XDG_ACTIVATION: bool = false;
pub(crate) const LINK_WITHOUT_FOCUS: crate::LinkActivation = crate::LinkActivation::Normal;
