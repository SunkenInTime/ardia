use gpui::{
    App, Bounds, FillOptions, Hsla, IntoElement, LineCap, LineJoin, PathBuilder, PathStyle, Pixels,
    Point, RenderOnce, StrokeOptions, Styled, Window, canvas, div, point, prelude::*, px as raw,
};

use state::TabId;

use crate::primitives::a11y::{Accessible, Role};
use crate::scale::px;
use crate::window::layout::Rect;

const EYES_WIDTH: f32 = 80.0;
const EYES_ABOVE_BAR: f32 = 10.0;
pub(crate) const REST: f64 = 2.0;
const SMALLEST_BROW: f32 = 44.0;

const GRID_LEFT: f32 = 1.05;
const GRID_WIDTH: f32 = 13.9;
const GRID_BOTTOM: f32 = 13.3;
const EYE_WIDTH: f32 = 6.4;
const EYE_RADIUS: f32 = EYE_WIDTH / 2.0;
const LID_CURVE: (f32, f32) = (1.1, 0.45);
const PUPIL: (f32, f32) = (1.35, 1.5);
const BROW_STROKE: f32 = 1.5;

pub(super) fn fit(room_above_bar: f32) -> bool {
    EYES_WIDTH * (room_above_bar / super::MARK_ABOVE_BAR).min(1.0) >= SMALLEST_BROW
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EyePose {
    gaze: (f32, f32),
    squint: f32,
    brow: f32,
}

impl EyePose {
    fn frame(elapsed: f64, reduce_motion: bool) -> (Self, bool) {
        let seconds = if reduce_motion {
            REST
        } else {
            elapsed.min(REST)
        };
        (Self::at(seconds), seconds < REST)
    }

    fn at(time: f64) -> Self {
        let eased = |start: f64, end: f64| {
            (1.0 - (1.0 - ((time - start) / (end - start)).clamp(0.0, 1.0)).powi(3)) as f32
        };
        let right = eased(0.35, 0.49) - eased(1.0, 1.14);
        EyePose {
            gaze: (-1.0 + 2.0 * right + 1.1 * eased(1.5, 1.66), right),
            squint: eased(1.55, 1.75),
            brow: eased(1.7, 2.0),
        }
    }
}

type GridPoint = (f32, f32);

fn waist(squint: f32) -> f32 {
    9.0 + 1.1 * squint
}

fn brow_points(brow: f32) -> ([GridPoint; 2], [GridPoint; 3]) {
    (
        [(1.6, 6.4 - 1.7 * brow), (7.0, 6.6 - 1.05 * brow)],
        [
            (8.9, 4.6 - 1.3 * brow),
            (11.0, 3.6 - 3.3 * brow),
            (14.7, 4.4 - 2.3 * brow),
        ],
    )
}

struct Grid {
    origin: Point<Pixels>,
    unit: f32,
}

impl Grid {
    fn within(bounds: Bounds<Pixels>, scale: f32) -> Self {
        let unit = EYES_WIDTH * scale / GRID_WIDTH;
        Grid {
            origin: point(
                bounds.center().x - raw((GRID_LEFT + GRID_WIDTH / 2.0) * unit),
                bounds.bottom() - raw(EYES_ABOVE_BAR * scale + GRID_BOTTOM * unit),
            ),
            unit,
        }
    }

    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + self.size(x, y)
    }

    fn size(&self, x: f32, y: f32) -> Point<Pixels> {
        point(raw(x * self.unit), raw(y * self.unit))
    }

    fn eyes(&self, pose: EyePose) -> PathBuilder {
        let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions::default()));
        let (corner, handle) = LID_CURVE;
        for (left, lid, drop) in [(GRID_LEFT, 3.25, 2.5), (8.55, 1.25, 1.3)] {
            let right = left + EYE_WIDTH;
            let top = 3.85 + lid * pose.squint;
            let waist = waist(pose.squint);
            let round = self.size(EYE_RADIUS, EYE_RADIUS);
            path.move_to(self.at(left, top + corner));
            path.cubic_bezier_to(
                self.at(left + corner, top),
                self.at(left, top + handle),
                self.at(left + handle, top),
            );
            path.line_to(self.at(right - corner, top));
            path.cubic_bezier_to(
                self.at(right, top + corner),
                self.at(right - handle, top),
                self.at(right, top + handle),
            );
            path.line_to(self.at(right, waist));
            path.arc_to(round, raw(0.0), false, true, self.at(left, waist));
            path.close();
            let (x, y) = (
                left + EYE_RADIUS + 0.9 * pose.gaze.0,
                6.7 + 0.8 * pose.gaze.1 + drop * pose.squint,
            );
            let pupil = self.size(PUPIL.0, PUPIL.1);
            path.move_to(self.at(x - PUPIL.0, y));
            path.arc_to(pupil, raw(0.0), false, true, self.at(x + PUPIL.0, y));
            path.arc_to(pupil, raw(0.0), false, true, self.at(x - PUPIL.0, y));
            path.close();
        }
        path
    }

    fn brows(&self, brow: f32) -> PathBuilder {
        let mut path = PathBuilder::fill().with_style(PathStyle::Stroke(StrokeOptions {
            line_width: BROW_STROKE * (2.0 * brow).min(1.0) * self.unit,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        }));
        let ([start, end], [from, bend, to]) = brow_points(brow);
        path.move_to(self.at(start.0, start.1));
        path.line_to(self.at(end.0, end.1));
        path.move_to(self.at(from.0, from.1));
        path.curve_to(self.at(to.0, to.1), self.at(bend.0, bend.1));
        path
    }
}

fn paint(bounds: Bounds<Pixels>, pose: EyePose, color: Hsla, window: &mut Window) {
    let grid = Grid::within(bounds, crate::scale::current());
    if let Ok(eyes) = grid.eyes(pose).build() {
        window.paint_path(eyes, color);
    }
    if pose.brow > 0.0
        && let Ok(brows) = grid.brows(pose.brow).build()
    {
        window.paint_path(brows, color);
    }
}

#[derive(IntoElement)]
pub(super) struct IncognitoEyes {
    pub tab: TabId,
    pub fresh: bool,
    pub color: Hsla,
    pub at: Rect,
}

impl RenderOnce for IncognitoEyes {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (pose, moving) = EyePose::frame(
            super::intro_seconds(&self.tab, self.fresh),
            cx.reduce_motion(),
        );
        if moving {
            window.request_animation_frame();
        }
        let color = self.color;
        div()
            .id("ntp-incognito-eyes")
            .debug_selector(|| "ntp-incognito-eyes".into())
            .a11y(Role::Heading, "Incognito")
            .absolute()
            .left(px(self.at.x))
            .top(px(self.at.y))
            .w(px(self.at.w))
            .h(px(self.at.h))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| paint(bounds, pose, color, window),
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eyes_look_around_then_raise_a_brow_and_stay() {
        let start = EyePose::at(0.0);
        assert_eq!(
            (start.gaze, start.squint, start.brow),
            ((-1.0, 0.0), 0.0, 0.0)
        );
        assert_eq!(EyePose::at(0.8).gaze, (1.0, 1.0));
        let back = EyePose::at(1.3);
        assert_eq!((back.gaze, back.squint, back.brow), ((-1.0, 0.0), 0.0, 0.0));
        let rest = EyePose::at(REST);
        assert_eq!((rest.squint, rest.brow), (1.0, 1.0));
        assert_eq!(rest, EyePose::at(f64::INFINITY));
        let nearly = EyePose::at(REST - 0.02);
        assert!(nearly.brow < 1.0 && nearly.brow > 0.99);
    }

    #[test]
    fn reduced_motion_always_draws_the_raised_brow_without_another_frame() {
        let rest = EyePose::at(REST);
        for elapsed in (0..=200)
            .map(|step| f64::from(step) / 100.0)
            .chain([f64::INFINITY])
        {
            assert_eq!(EyePose::frame(elapsed, true), (rest, false));
            assert_eq!(
                EyePose::frame(elapsed, false),
                (EyePose::at(elapsed), elapsed < REST)
            );
        }
    }

    #[test]
    fn every_pose_stays_inside_the_logo_frame_and_off_the_bar() {
        let bounds = Bounds::new(
            point(raw(40.0), raw(20.0)),
            gpui::size(
                raw(super::super::MARK_SIZE),
                raw(super::super::MARK_ABOVE_BAR),
            ),
        );
        let grid = Grid::within(bounds, 1.0);
        let half = BROW_STROKE / 2.0;
        for step in 0..=200 {
            let pose = EyePose::at(f64::from(step) / 100.0);
            let feet = grid.at(GRID_LEFT, waist(pose.squint) + EYE_RADIUS);
            assert!(feet.x >= bounds.left());
            assert!(
                feet.y <= bounds.bottom() - raw(EYES_ABOVE_BAR - 0.1),
                "{pose:?}"
            );
            let ([start, end], [from, bend, to]) = brow_points(pose.brow);
            let curve = (0..=20).map(|step| {
                let t = step as f32 / 20.0;
                let mix = |a: f32, b: f32, c: f32| {
                    (1.0 - t) * (1.0 - t) * a + 2.0 * (1.0 - t) * t * b + t * t * c
                };
                (mix(from.0, bend.0, to.0), mix(from.1, bend.1, to.1))
            });
            for (x, y) in curve.chain([start, end]) {
                assert!(grid.at(x - half, y).x >= bounds.left());
                assert!(grid.at(x + half, y).x <= bounds.right());
                assert!(grid.at(x, y - half).y >= bounds.top(), "{pose:?}");
            }
            assert!(grid.eyes(pose).build().is_ok() && grid.brows(pose.brow).build().is_ok());
        }
    }
}
