use gpui::{AnyElement, App, IntoElement, Window};
use gpui_macos::{GlassButton, GlassControls};

use super::NavigationCapsule;
use crate::scale::px;

pub(super) fn glass_capsule(
    capsule: &NavigationCapsule,
    height: f32,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    if !capsule.p.glass {
        return None;
    }
    let controls = GlassControls {
        id: capsule.id,
        dark: capsule.p.dark,
        width: px(2. * height),
        height: px(height),
        buttons: [
            GlassButton {
                symbol: "chevron.left",
                label: crate::i18n::t(capsule.labels[0]),
            },
            GlassButton {
                symbol: "chevron.right",
                label: crate::i18n::t(capsule.labels[1]),
            },
        ],
    };
    controls
        .element(&capsule.enabled, capsule.on_navigate.clone(), window, cx)
        .map(IntoElement::into_any_element)
}
