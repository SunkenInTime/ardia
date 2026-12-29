use gpui::{App, Bounds, DisplayId, Pixels, Point, Size, WindowOptions};

type Monitor = (Bounds<Pixels>, Bounds<Pixels>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpeningDisplay {
    id: DisplayId,
    pub bounds: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    only: bool,
}

impl OpeningDisplay {
    pub fn choose(from_link: bool, cx: &mut App) -> Option<OpeningDisplay> {
        if cx.compositor_name() == super::WAYLAND_COMPOSITOR {
            return None;
        }
        let active = (!from_link).then(|| active_window(cx)).flatten();
        let at = active.or_else(|| cx.pointer_position())?;
        let displays: Vec<(DisplayId, Vec<Monitor>)> = cx
            .displays()
            .into_iter()
            .map(|display| (display.id(), display.monitor_bounds()))
            .collect();
        among(&displays, at)
    }

    pub fn centered(self, size: Size<Pixels>) -> Bounds<Pixels> {
        Bounds::centered_at(self.visible.center(), size.min(&self.visible.size))
    }

    pub fn place(self, options: &mut WindowOptions) {
        options.display_id = Some(self.id);
        options.restore_position = !self.only;
    }
}

fn active_window(cx: &mut App) -> Option<(DisplayId, Point<Pixels>)> {
    let id = crate::keybindings::page_keyboard::window_with_keyboard(cx)?;
    let window = cx.windows().into_iter().find(|w| w.window_id() == id)?;
    window
        .update(cx, |_, window, cx| {
            Some((window.display(cx)?.id(), window.bounds().center()))
        })
        .ok()?
}

fn among(
    displays: &[(DisplayId, Vec<Monitor>)],
    (id, at): (DisplayId, Point<Pixels>),
) -> Option<OpeningDisplay> {
    let (_, monitors) = displays.iter().find(|(display, _)| *display == id)?;
    let nearest = || {
        monitors
            .iter()
            .min_by(|(a, _), (b, _)| away(a, at).total_cmp(&away(b, at)))
    };
    let &(bounds, visible) = monitors
        .iter()
        .find(|(bounds, _)| bounds.contains(&at))
        .or_else(nearest)?;
    Some(OpeningDisplay {
        id,
        bounds,
        visible,
        only: displays.len() == 1 && monitors.len() == 1,
    })
}

fn away(bounds: &Bounds<Pixels>, at: Point<Pixels>) -> f32 {
    let beside = |low: Pixels, high: Pixels, at: Pixels| {
        f32::from(low - at).max(f32::from(at - high)).max(0.0)
    };
    beside(bounds.left(), bounds.right(), at.x) + beside(bounds.top(), bounds.bottom(), at.y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn left() -> DisplayId {
        DisplayId::new(1)
    }

    fn right() -> DisplayId {
        DisplayId::new(2)
    }

    fn monitor(x: f32, width: f32) -> Monitor {
        let whole = Bounds::new(point(px(x), px(0.)), size(px(width), px(1000.)));
        let above_the_bar = Bounds::new(whole.origin, size(px(width), px(960.)));
        (whole, above_the_bar)
    }

    fn at(x: f32) -> Point<Pixels> {
        point(px(x), px(400.))
    }

    #[test]
    fn the_monitor_with_the_point_is_chosen_whether_displays_are_apart_or_share_one_screen() {
        let (first, second) = (monitor(0., 1600.), monitor(1600., 1200.));
        let apart = [(left(), vec![first]), (right(), vec![second])];
        let shared = [(left(), vec![first, second])];
        for (displays, id, x, expected) in [
            (&apart[..], left(), 10., first),
            (&apart, right(), 1700., second),
            (&shared, left(), 1599., first),
            (&shared, left(), 1600., second),
            (&shared, left(), 1601., second),
            (&shared, left(), 9000., second),
            (&shared, left(), -50., first),
        ] {
            let chosen = among(displays, (id, at(x))).expect("a display");
            assert_eq!((chosen.bounds, chosen.visible), expected, "{x}");
            assert_eq!(chosen.id, id);
            assert!(!chosen.only, "several monitors ask for their position");
        }
    }

    #[test]
    fn a_window_is_centred_beside_the_bar_and_never_larger_than_the_room_there() {
        let alone = [(left(), vec![monitor(0., 1600.)])];
        let chosen = among(&alone, (left(), at(10.))).expect("a display");
        let fits = chosen.centered(size(px(900.), px(640.)));
        assert_eq!(
            fits,
            Bounds::new(point(px(350.), px(160.)), size(px(900.), px(640.)))
        );
        assert_eq!(chosen.centered(size(px(9000.), px(9000.))), chosen.visible);
    }

    #[test]
    fn one_monitor_leaves_the_place_to_the_desktop_and_an_unplugged_one_to_the_fallback() {
        let alone = [(left(), vec![monitor(0., 1600.)])];
        assert!(among(&alone, (left(), at(10.))).expect("a display").only);
        assert_eq!(among(&alone, (right(), at(10.))), None);
        assert_eq!(among(&[(left(), Vec::new())], (left(), at(10.))), None);
    }
}
