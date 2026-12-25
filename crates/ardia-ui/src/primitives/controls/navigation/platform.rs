use gpui::{AnyElement, App, Window};

use super::NavigationCapsule;

pub(super) fn glass_capsule(
    _capsule: &NavigationCapsule,
    _height: f32,
    _window: &mut Window,
    _cx: &mut App,
) -> Option<AnyElement> {
    None
}
