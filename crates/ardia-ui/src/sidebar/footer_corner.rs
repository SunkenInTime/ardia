use ardia_state::model::EffectiveLayout;
use ardia_theme::tokens::icon_button;

use crate::sidebar::footer::plugin_band;
use crate::sidebar::header::{DOWNLOADS_SIZE, footer_downloads_inset};
use crate::window::chrome::Chrome;
use crate::window::layout::ChromeLayout;

const SOFTENING: f32 = 3.0;

pub fn footer_corner(layout: &ChromeLayout) -> Option<f32> {
    let docked_left = layout.layout != EffectiveLayout::TopStrip
        && layout.peek.is_none()
        && layout.sidebar.is_some()
        && !layout.trailing;
    let outer = layout.window_edge_radius;
    (docked_left && outer > 0.0).then(|| {
        let concentric =
            icon_button::nested_radius(outer, footer_downloads_inset(), DOWNLOADS_SIZE);
        (concentric + SOFTENING).min(DOWNLOADS_SIZE / 2.0)
    })
}

pub fn in_window_corner(c: &Chrome) -> bool {
    footer_corner(c.layout).is_some() && plugin_band(c) <= 0.0
}

pub fn footer_corner_radius(c: &Chrome, own: f32, chosen: bool) -> f32 {
    match footer_corner(c.layout).filter(|_| plugin_band(c) <= 0.0) {
        Some(corner) if chosen => own.min(corner),
        Some(corner) => corner,
        None => own,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::layout::{LayoutInput, chrome_layout};

    #[test]
    fn the_footer_corner_button_rounds_with_the_corner_beside_it() {
        let docked = LayoutInput {
            dock: 1.0,
            ..LayoutInput::for_tests(EffectiveLayout::ArcSidebar)
        };
        let corner = |input| footer_corner(&chrome_layout(input));
        assert_eq!(corner(docked), Some(19.0 - footer_downloads_inset()));
        for (window_edge_radius, radius) in [(26.0, Some(15.0)), (8.0, Some(7.0)), (0.0, None)] {
            let input = LayoutInput {
                window_edge_radius,
                ..docked
            };
            assert_eq!(corner(input), radius, "window {window_edge_radius}");
        }
        let trailing = LayoutInput {
            trailing: true,
            ..docked
        };
        assert_eq!(corner(trailing), None);
        let floating = LayoutInput {
            dock: 0.0,
            peek: 1.0,
            ..docked
        };
        assert_eq!(corner(floating), None);
        assert_eq!(
            corner(LayoutInput {
                layout: EffectiveLayout::TopStrip,
                ..docked
            }),
            None
        );
    }
}
