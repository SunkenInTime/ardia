use ardia_state::model::Frame;
use gpui::{App, Pixels, Point};

use crate::window::saved_frame::{APP_SAVES_FRAMES, placement_for_drop};

pub const TORN_OFF_GRAB: (f64, f64) = (90.0, 70.0);

pub(crate) fn frame(
    from: Frame,
    origin: Point<Pixels>,
    at: (f32, f32),
    scale: f32,
    cx: &App,
) -> Frame {
    if APP_SAVES_FRAMES {
        placement_for_drop(from_the_top(from, origin, at, scale), cx)
    } else {
        from_the_bottom(from, at, scale)
    }
}

fn from_the_top(from: Frame, origin: Point<Pixels>, at: (f32, f32), scale: f32) -> Frame {
    let scale = f64::from(scale);
    let corner = |origin: Pixels, at: f32, grab: f64| {
        (f64::from(f32::from(origin)) + (f64::from(at) - grab) * scale).round()
    };
    Frame::new(
        corner(origin.x, at.0, TORN_OFF_GRAB.0),
        corner(origin.y, at.1, TORN_OFF_GRAB.1),
        from.width,
        from.height,
    )
}

fn from_the_bottom(from: Frame, at: (f32, f32), scale: f32) -> Frame {
    let scale = f64::from(scale);
    let x = from.x + f64::from(at.0) * scale;
    let y = from.y + from.height - f64::from(at.1) * scale;
    Frame::new(
        (x - TORN_OFF_GRAB.0 * scale).round(),
        (y - from.height + TORN_OFF_GRAB.1 * scale).round(),
        from.width,
        from.height,
    )
}

#[cfg(test)]
mod tests {
    use gpui::{point, px};

    use super::*;

    #[test]
    fn a_tab_dropped_outside_opens_a_window_whose_grab_offsets_are_root_points_at_the_scale() {
        let from = Frame::new(5000.0, 0.0, 1000.0, 800.0);
        assert_eq!(
            from_the_bottom(from, (700.0, 100.0), 1.5),
            Frame::new(
                5000.0 + 1050.0 - 135.0,
                800.0 - 150.0 - 800.0 + 105.0,
                1000.0,
                800.0
            )
        );
        assert_eq!(
            from_the_bottom(Frame::new(100.0, 200.0, 1000.0, 800.0), (40.0, 60.0), 1.0),
            Frame::new(50.0, 210.0, 1000.0, 800.0)
        );
    }

    #[test]
    fn a_window_saved_from_the_top_of_the_screen_opens_as_far_down_as_the_tab_was_dropped() {
        let restored = Frame::new(300.0, 150.0, 1000.0, 800.0);
        let origin = point(px(20.0), px(10.0));
        for (at, scale, corner) in [
            ((700.0, 600.0), 1.0, (630.0, 540.0)),
            ((-150.0, 100.0), 1.0, (-220.0, 40.0)),
            ((700.0, 600.0), 1.5, (935.0, 805.0)),
        ] {
            assert_eq!(
                from_the_top(restored, origin, at, scale),
                Frame::new(corner.0, corner.1, 1000.0, 800.0)
            );
        }
    }

    #[gpui::test]
    fn a_lower_drop_opens_a_lower_window_in_the_direction_the_platform_counts(
        cx: &mut gpui::TestAppContext,
    ) {
        let from = Frame::new(20.0, 10.0, 900.0, 500.0);
        let origin = point(px(20.0), px(10.0));
        let [high, low] =
            cx.update(|cx| [100.0, 600.0].map(|y| frame(from, origin, (150.0, y), 1.0, cx).y));
        let down = if APP_SAVES_FRAMES { 500.0 } else { -500.0 };
        assert_eq!(low - high, down);
    }
}
