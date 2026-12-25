use super::small_chrome::{
    SMALL_BAR_BUTTON, SMALL_BAR_GAP, SMALL_FIELD_GAP, SMALL_FIELD_HEIGHT, bar_trailing,
    buttons_width,
};
use super::{
    KeepOnTopButton, LittleArdiaWindowView, field_left, profile_button_shown,
};
use crate::content::toolbar::{FIELD_MIN_WIDTH, LittleExtensions};
use crate::window::chrome::Chrome;
use ardia_theme::layout::LITTLE_ARDIA_BAR_HEIGHT;
use std::sync::Arc;

impl LittleArdiaWindowView {
    pub(super) fn close_extension_popup(&self) -> bool {
        crate::window::overlay_layers::close_extension_popup(self.host.as_ref(), &self.window_id)
    }
}

pub(super) fn bar_profile(c: &Chrome) -> Option<Arc<ardia_state::profiles::Profile>> {
    profile_button_shown(c.state, c.window)
        .then(|| c.state.profile(c.window.profile_id.as_str()).cloned())
        .flatten()
}

const READABLE_ADDRESS: f32 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShownButtons {
    pub(super) keep_on_top: bool,
    pub(super) copy: bool,
    extensions: bool,
}

fn shown_buttons(keep_on_top: bool, always: usize, room: f32) -> ShownButtons {
    let left = |optional: usize| room - buttons_width(always + optional) - SMALL_FIELD_GAP;
    let every = usize::from(keep_on_top) + 1;
    let readable = |optional: usize| left(optional) >= READABLE_ADDRESS;
    ShownButtons {
        keep_on_top: keep_on_top && readable(every),
        copy: readable(1),
        extensions: left(every) - SMALL_BAR_BUTTON - SMALL_BAR_GAP >= READABLE_ADDRESS,
    }
}

pub(super) struct BarTrailing {
    pub(super) right: f32,
    pub(super) buttons: ShownButtons,
    pub(super) extensions: Option<LittleExtensions>,
}

pub(super) fn field_trailing(c: &Chrome) -> BarTrailing {
    let always = 1 + usize::from(bar_profile(c).is_some());
    let buttons = shown_buttons(
        c.ui.keep_on_top != KeepOnTopButton::Hidden,
        always,
        c.layout.width - field_left(c.layout.window_frame) - bar_trailing(c) - SMALL_BAR_GAP,
    );
    let count = always + usize::from(buttons.keep_on_top) + usize::from(buttons.copy);
    let right = bar_trailing(c) + buttons_width(count) + SMALL_FIELD_GAP;
    let available = c.layout.width - field_left(c.layout.window_frame) - right - SMALL_BAR_GAP;
    let room = (available - FIELD_MIN_WIDTH).max(available.min(SMALL_BAR_BUTTON));
    let extensions = buttons
        .extensions
        .then(|| LittleExtensions::new(c, room))
        .flatten();
    let extra = extensions
        .as_ref()
        .map_or(0., |row| row.width() + SMALL_BAR_GAP);
    BarTrailing {
        right: right + extra,
        buttons,
        extensions,
    }
}

pub fn field_anchor(c: &Chrome) -> crate::omnibox::frame::UrlAnchor {
    crate::omnibox::frame::UrlAnchor {
        left: field_left(c.layout.window_frame),
        top: (LITTLE_ARDIA_BAR_HEIGHT - SMALL_FIELD_HEIGHT) / 2.0,
        width: (c.layout.width - field_left(c.layout.window_frame) - field_trailing(c).right).max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_bar_gives_up_buttons_before_the_address() {
        for profile in [0, 1] {
            for keep_on_top in [false, true] {
                let mut before = 0;
                for width in 0..600 {
                    let room = width as f32;
                    let shown = shown_buttons(keep_on_top, 1 + profile, room);
                    let extra = [shown.keep_on_top, shown.copy, shown.extensions]
                        .into_iter()
                        .filter(|shown| *shown)
                        .count();
                    assert!(extra >= before, "more room never hides a button");
                    before = extra;
                    let left = room - buttons_width(1 + profile + extra) - SMALL_FIELD_GAP;
                    assert!(extra == 0 || left >= READABLE_ADDRESS, "{width}: {shown:?}");
                }
                assert_eq!(before, 2 + usize::from(keep_on_top));
            }
        }
    }
}
