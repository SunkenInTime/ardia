use gpui::{AnyElement, App, Window};

use super::{Toggle, ToggleLook};

pub(super) fn dimensions(look: ToggleLook, _glass: bool) -> (f32, f32) {
    let metrics = look.metrics();
    (metrics.width, metrics.height)
}

pub(super) fn native_switch(
    _toggle: &Toggle,
    _window: &mut Window,
    _cx: &mut App,
) -> Option<AnyElement> {
    None
}
