use gpui::{Bounds, Pixels, Point, Window};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
}

impl ScreenRect {
    pub fn for_window(window: &Window) -> Self {
        let (bounds, scale) = window.cross_window_bounds();
        Self::new(bounds, scale)
    }

    fn new(bounds: Bounds<Pixels>, scale: f32) -> Self {
        let (x, y) = crate::scale::logical_point(bounds.origin);
        let (w, h) = crate::scale::logical_size(bounds.size);
        Self {
            x: x * scale,
            y: y * scale,
            w: w * scale,
            h: h * scale,
            scale,
        }
    }

    pub fn desktop(&self, position: Point<Pixels>) -> (f32, f32) {
        let (x, y) = crate::scale::logical_point(position);
        (self.x + x * self.scale, self.y + y * self.scale)
    }

    pub fn local(&self, point: (f32, f32)) -> (f32, f32) {
        (
            (point.0 - self.x) / self.scale,
            (point.1 - self.y) / self.scale,
        )
    }

    pub fn contains(&self, point: (f32, f32)) -> bool {
        point.0 >= self.x
            && point.0 < self.x + self.w
            && point.1 >= self.y
            && point.1 < self.y + self.h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::strip_drag::{
        Release, forget_window, incoming, moved, note_bounds, release,
    };
    use gpui::{point, px, size};
    use state::{TabId, WindowId};

    fn frame(x: f32, y: f32, width: f32, scale: f32) -> ScreenRect {
        ScreenRect::new(
            Bounds::new(
                point(px(x / scale), px(y / scale)),
                size(px(width / scale), px(900. / scale)),
            ),
            scale,
        )
    }

    #[test]
    fn two_displays_keep_empty_desktop_and_local_drop_positions_distinct() {
        let a = WindowId::new("main");
        let b = WindowId::new("external");
        let tab = TabId::new("dragged");
        for (left_scale, right_scale) in [(1., 1.), (1., 1.5), (1.5, 1.), (1.5, 1.5)] {
            for (dx, dy) in [(2560., 0.), (-2560., 0.), (0., -1440.), (0., 1440.)] {
                let left = frame(100., -1200., 1100., left_scale);
                let right = frame(dx + 200., dy - 1200., 1100., right_scale);
                note_bounds(&a, left);
                note_bounds(&b, right);
                assert_eq!((left.scale, right.scale), (left_scale, right_scale));
                for (source, from, target, to, shift, gap) in [
                    (&a, left, &b, right, (dx + 100., dy), 1150.),
                    (&b, right, &a, left, (-dx - 100., -dy), -50.),
                ] {
                    let at = point(px(gap / from.scale), px(120. / from.scale));
                    moved(source, &tab, from.desktop(at));
                    assert_eq!(incoming(target, &[]), None);
                    let Some(Release::Outside { at, .. }) = release(source, &[]) else {
                        panic!("empty desktop must tear off");
                    };
                    assert!((at.0 * from.scale - gap).abs() < 0.001);
                    assert!((at.1 * from.scale - 120.).abs() < 0.001);

                    let position = point(
                        px((shift.0 + 60.) / from.scale),
                        px((shift.1 + 120.) / from.scale),
                    );
                    moved(source, &tab, from.desktop(position));
                    let local = incoming(target, &[]).unwrap();
                    assert!((local.0 * to.scale - 60.).abs() < 0.001);
                    assert!((local.1 * to.scale - 120.).abs() < 0.001);
                    let Some(Release::Across(landing)) = release(source, &[]) else {
                        panic!("the other display must receive the tab");
                    };
                    assert_eq!(&landing.window, target);
                }
                forget_window(&a);
                forget_window(&b);
            }
        }
    }
}
