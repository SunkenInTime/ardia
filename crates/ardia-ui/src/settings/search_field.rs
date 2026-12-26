use ardia_theme::tokens::bar_button;
use gpui::{AnyElement, App, Context, IntoElement, ParentElement, Styled, Window, div, prelude::*};

use super::{PANE_TILE, SettingsWindowView};
use crate::primitives::controls::{KeyCap, field_metrics, search_field_box};
use crate::primitives::glass::{GlassRole, glass_surface_styled};
use crate::primitives::text_input;
use crate::primitives::tokens::{
    HAIRLINE, THICK_HAIRLINE, border, capsule, line_height, space, spacing, type_size,
};
use crate::scale::px;
use crate::window::caption_buttons::{WindowFrame, captions, maximized_for_buttons, platform};

const SEARCH_IN_TOOLBAR_ROW: f32 = (super::TITLEBAR - field_metrics::TEXT_HEIGHT) / 2.0;

fn slash_hint_ink(p: &crate::look::Palette) -> gpui::Hsla {
    p.panel_text.supporting
}

pub(super) fn nav_top(window: &Window) -> f32 {
    let platform = platform();
    let in_toolbar_row = platform == ardia_state::shortcuts::Platform::Linux
        && captions(
            platform,
            maximized_for_buttons(platform, window),
            WindowFrame::of(window, window.is_fullscreen()),
        )
        .is_empty();
    if in_toolbar_row {
        SEARCH_IN_TOOLBAR_ROW
    } else {
        super::TITLEBAR
    }
}

impl SettingsWindowView {
    fn can_focus_search_with_slash(&self, window: &Window, cx: &App) -> bool {
        self.recording.is_none()
            && !self.key_searching
            && self.menu.is_none()
            && !self.scale_menu
            && self.clean_up_sheet.is_none()
            && !self.site_sheet.is_open()
            && self.rename_sheet.is_none()
            && self.container_sheet.is_none()
            && !self.automations.has_sheet()
            && !self.sub.sheet_open()
            && self.sync.sheet.is_none()
            && !self.people.read(cx).is_open()
            && (self.focus.is_focused(window)
                || !window
                    .context_stack()
                    .iter()
                    .any(|context| context.contains(text_input::CONTEXT)))
    }

    pub(super) fn focus_search_on_slash(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key_char.as_deref() == Some("/")
            && !event.prefer_character_input
            && !event.keystroke.modifiers.modified()
            && self.can_focus_search_with_slash(window, cx)
        {
            cx.stop_propagation();
            text_input::focus_input(&self.search, window, cx);
            ardia_telemetry::counts::count("settings_search_slash_focuses");
        }
    }

    pub(super) fn search_field(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let mut p = self.look.p;
        if self.look.glass {
            p.field = p.url_pill;
        }
        let search_icon = space::L;
        let hint_target = space::XXL;
        let hint =
            (self.query.is_empty() && self.can_focus_search_with_slash(window, cx)).then(|| {
                crate::primitives::controls::PushButton::press_target(
                    "settings-search-hint",
                    "Focus Settings search",
                    cx.listener(|view, _, window, cx| {
                        window.prevent_default();
                        text_input::focus_input(&view.search, window, cx);
                    }),
                )
                .debug_selector(|| "settings-search-hint".into())
                .flex_none()
                .size(px(hint_target))
                .mr(px((search_icon - hint_target) / 2.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_text()
                .child(
                    KeyCap::hint("/", &p)
                        .size(px(bar_button::GLYPH_BOX))
                        .border(px(HAIRLINE))
                        .border_color(p.control_border)
                        .text_size(px(type_size::badge()))
                        .line_height(px(line_height::badge()))
                        .pl(px(THICK_HAIRLINE))
                        .pb(px(space::XXS))
                        .text_color(slash_hint_ink(&p)),
                )
            });
        let label_start = spacing(space::M) * 2. + PANE_TILE;
        let icon_end = border::FIELD + space::ML + search_icon;
        let field = search_field_box(&self.search, &p)
            .gap(px(label_start - icon_end))
            .id("settings-search")
            .occlude()
            .debug_selector(|| "settings-search".into())
            .children(hint);
        if !self.look.glass {
            return field.into_any_element();
        }
        div()
            .relative()
            .child(glass_surface_styled(
                div()
                    .id("settings-search-glass")
                    .absolute()
                    .inset_0()
                    .rounded(px(capsule(field_metrics::TEXT_HEIGHT))),
                GlassRole::Command.style(p.glass_panel_tint),
            ))
            .child(field)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::slash_hint_ink;
    use ardia_theme::{ProfileColor, Theme, ThemeFamily};

    #[test]
    fn slash_hint_ink_raises_contrast_in_high_contrast_mode() {
        for dark in [false, true] {
            let base = Theme::preset(ThemeFamily::Preset(ProfileColor::Neutral), dark);
            let high = base.high_contrast();
            let base_p =
                crate::look::Palette::new(&base, &base.treatment(), base.roles.text_primary);
            let high_p =
                crate::look::Palette::new(&high, &high.treatment(), high.roles.text_primary);
            let base_ink = slash_hint_ink(&base_p);
            let high_ink = slash_hint_ink(&high_p);
            assert!(high_ink.a > base_ink.a);
            assert!(high_ink.a >= ardia_theme::tokens::HIGH_CONTRAST_INK.secondary - 1e-4);
        }
    }
}
