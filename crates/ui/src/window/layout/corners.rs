use super::{ChromeLayout, WINDOW_CORNER_RADIUS};
use crate::host::WindowCorner;

pub fn window_corner_in(measured: Option<WindowCorner>) -> WindowCorner {
    let plausible = |radius: f32| radius.is_finite() && radius >= 0.0;
    let corner = measured
        .filter(|corner| plausible(corner.current) && plausible(corner.windowed))
        .unwrap_or(WindowCorner::same(WINDOW_CORNER_RADIUS));
    let scale = crate::scale::current();
    WindowCorner {
        current: corner.current / scale,
        windowed: corner.windowed / scale,
    }
}

impl ChromeLayout {
    pub(crate) fn resize_corner_room(&self, right: f32, top: f32) -> f32 {
        let [reach, depth] = self.resize_corner;
        if top >= depth {
            return 0.0;
        }
        (reach - (self.width - right)).max(0.0)
    }

    pub(crate) fn page_corner_radius(&self) -> f32 {
        const CONTINUOUS_INSET_CORRECTION: f32 = 0.04;
        let radius = self.frame.radius;
        if gpui::BorderStyle::CONTINUOUS_EXTENT > 1.0
            && self.window_edge_radius > 0.0
            && radius > 0.0
        {
            radius + self.frame.inset * CONTINUOUS_INSET_CORRECTION
        } else {
            radius
        }
    }
}
