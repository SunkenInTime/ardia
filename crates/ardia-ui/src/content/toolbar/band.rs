use crate::chrome_slots::{self, SlotId};
use crate::scale::px;
use crate::window::chrome::Chrome;
use ardia_state::TabId;
use gpui::{Hsla, ParentElement, Styled, div};

pub(super) fn paints_top_curve(c: &Chrome, tab: &TabId) -> bool {
    gpui::BorderStyle::CONTINUOUS_EXTENT > 1.0
        && !chrome_slots::shown_for(
            SlotId::ToolbarRoot,
            c.window.id.as_str(),
            Some(tab.as_str()),
        )
}

pub(crate) fn top_band<E: Styled + ParentElement>(
    band: E,
    height: f32,
    corners: gpui::Corners<f32>,
    fill: Hsla,
) -> E {
    if fill.a == 0.0 {
        return band;
    }
    let (left, right) = (corners.top_left, corners.top_right);
    let max_radius = left.max(right);
    let extent = gpui::BorderStyle::CONTINUOUS_EXTENT.max(1.0);
    let diameter = 2.0 * max_radius * extent;
    if max_radius <= 0.0 || height >= diameter {
        return band
            .rounded_tl(px(left))
            .rounded_tr(px(right))
            .continuous_corners()
            .bg(fill);
    }
    band.child(
        div().absolute().inset_0().overflow_hidden().child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(px(diameter).ceil())
                .rounded_tl(px(left))
                .rounded_tr(px(right))
                .continuous_corners()
                .bg(fill),
        ),
    )
}

pub fn band_corners(radius: f32) -> (f32, f32) {
    (radius, radius)
}
