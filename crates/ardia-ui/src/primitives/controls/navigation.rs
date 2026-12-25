use super::{IconButton, ValueHandler};
use crate::look::Palette;
use crate::primitives::icons::Icon;
use crate::scale::px;
use ardia_theme::tokens::{icon_button, space};
use gpui::{App, IntoElement, RenderOnce, Window, div, prelude::*};

#[cfg_attr(target_os = "macos", path = "navigation/macos.rs")]
mod platform;

#[derive(IntoElement)]
pub(crate) struct NavigationCapsule {
    pub id: &'static str,
    pub p: Palette,
    pub labels: [&'static str; 2],
    pub enabled: [bool; 2],
    pub on_navigate: ValueHandler<usize>,
}

impl RenderOnce for NavigationCapsule {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = icon_button::TOOLBAR;
        let windows =
            crate::window::caption_buttons::platform() == ardia_state::shortcuts::Platform::Windows;
        let height = size.box_size + 2. * space::XS;
        if let Some(native) = platform::glass_capsule(&self, height, window, cx) {
            return native;
        }
        let button = |index: usize, glyph, selector| {
            let navigate = self.on_navigate.clone();
            div()
                .size(px(height))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    IconButton::new((self.id, index), glyph, &self.p)
                        .selector(selector)
                        .size(size)
                        .when(!windows, |button| button.capsule())
                        .disabled(!self.enabled[index])
                        .tooltip(self.labels[index], &self.p)
                        .on_click(move |_, window, cx| navigate(index, window, cx)),
                )
        };
        div()
            .flex_none()
            .flex()
            .when(!windows, |group| {
                group.rounded_full().bg(self.p.prompt_fill)
            })
            .child(button(0, Icon::ChevronLeft, "settings-back"))
            .child(button(1, Icon::ChevronRight, "settings-forward"))
            .into_any_element()
    }
}
