use gpui::CursorStyle;

use super::model::CaptureRect;

pub const SMALLEST_SELECTION: f32 = 8.0;
pub const GRIP_REACH: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Near,
    Far,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Whole,
    Edge {
        across: Option<Side>,
        down: Option<Side>,
    },
}

const fn edge(across: Option<Side>, down: Option<Side>) -> Grip {
    Grip::Edge { across, down }
}

pub const HANDLES: [Grip; 8] = [
    edge(Some(Side::Near), Some(Side::Near)),
    edge(None, Some(Side::Near)),
    edge(Some(Side::Far), Some(Side::Near)),
    edge(Some(Side::Far), None),
    edge(Some(Side::Far), Some(Side::Far)),
    edge(None, Some(Side::Far)),
    edge(Some(Side::Near), Some(Side::Far)),
    edge(Some(Side::Near), None),
];

enum Along {
    Middle,
    At(Side),
}

fn along(at: f32, start: f32, length: f32, reach: f32) -> Option<Along> {
    let (near, far) = (at - start, start + length - at);
    if near < -reach || far < -reach {
        return None;
    }
    let inner = reach.min(length / 4.0);
    Some(if near <= inner && near <= far {
        Along::At(Side::Near)
    } else if far <= inner {
        Along::At(Side::Far)
    } else {
        Along::Middle
    })
}

fn spot(side: Option<Side>, start: f32, length: f32) -> f32 {
    match side {
        Some(Side::Near) => start,
        Some(Side::Far) => start + length,
        None => start + length / 2.0,
    }
}

impl Grip {
    pub fn at(selection: CaptureRect, point: (f32, f32), reach: f32) -> Option<Grip> {
        let across = along(point.0, selection.x, selection.w, reach)?;
        let down = along(point.1, selection.y, selection.h, reach)?;
        Some(match (across, down) {
            (Along::Middle, Along::Middle) => Grip::Whole,
            (Along::At(side), Along::Middle) => edge(Some(side), None),
            (Along::Middle, Along::At(side)) => edge(None, Some(side)),
            (Along::At(across), Along::At(down)) => edge(Some(across), Some(down)),
        })
    }

    pub fn center(self, selection: CaptureRect) -> (f32, f32) {
        match self {
            Grip::Whole => selection.center(),
            Grip::Edge { across, down } => (
                spot(across, selection.x, selection.w),
                spot(down, selection.y, selection.h),
            ),
        }
    }

    pub fn cursor(self) -> CursorStyle {
        match self {
            Grip::Whole => CursorStyle::OpenHand,
            Grip::Edge {
                across: Some(across),
                down: Some(down),
            } if across == down => CursorStyle::ResizeUpLeftDownRight,
            Grip::Edge {
                across: Some(_),
                down: Some(_),
            } => CursorStyle::ResizeUpRightDownLeft,
            Grip::Edge {
                across: Some(_),
                down: None,
            } => CursorStyle::ResizeLeftRight,
            Grip::Edge { across: None, .. } => CursorStyle::ResizeUpDown,
        }
    }
}

fn stretched(start: f32, length: f32, side: Option<Side>, by: f32, limit: f32) -> (f32, f32) {
    let (fixed, moving, outward) = match side {
        None => return (start, length),
        Some(Side::Near) => (start + length, start + by, -1.0),
        Some(Side::Far) => (start, start + length + by, 1.0),
    };
    let moving = moving.clamp(0.0, limit);
    let reach = moving - fixed;
    let toward = if reach == 0.0 {
        outward
    } else {
        reach.signum()
    };
    let length = reach.abs().max(SMALLEST_SELECTION).min(limit);
    let start = if toward > 0.0 { fixed } else { fixed - length };
    (start.clamp(0.0, limit - length), length)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub grip: Grip,
    pub from: CaptureRect,
    pub at: (f32, f32),
}

impl Held {
    pub fn dragged_to(&self, point: (f32, f32), bounds: (f32, f32)) -> CaptureRect {
        let by = (point.0 - self.at.0, point.1 - self.at.1);
        let from = self.from;
        match self.grip {
            Grip::Whole => CaptureRect {
                x: (from.x + by.0).clamp(0.0, (bounds.0 - from.w).max(0.0)),
                y: (from.y + by.1).clamp(0.0, (bounds.1 - from.h).max(0.0)),
                ..from
            },
            Grip::Edge { across, down } => {
                let (x, w) = stretched(from.x, from.w, across, by.0, bounds.0);
                let (y, h) = stretched(from.y, from.h, down, by.1, bounds.1);
                CaptureRect { x, y, w, h }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Selection {
    pub rect: CaptureRect,
    pub bounds: (f32, f32),
    pub block: bool,
    pub held: Option<Held>,
}

impl Selection {
    pub fn press(&mut self, point: (f32, f32), reach: f32) -> bool {
        self.held = Grip::at(self.rect, point, reach).map(|grip| Held {
            grip,
            from: self.rect,
            at: point,
        });
        self.held.is_some()
    }

    pub fn move_to(&mut self, point: (f32, f32)) {
        let Some(held) = self.held else {
            return;
        };
        let rect = held.dragged_to(point, self.bounds);
        if rect != self.rect {
            self.rect = rect;
            self.block = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: (f32, f32) = (800.0, 600.0);
    const RECT: CaptureRect = CaptureRect {
        x: 100.0,
        y: 80.0,
        w: 200.0,
        h: 100.0,
    };

    fn inside(rect: CaptureRect) -> bool {
        rect.x >= 0.0
            && rect.y >= 0.0
            && rect.x + rect.w <= BOUNDS.0
            && rect.y + rect.h <= BOUNDS.1
            && rect.w >= SMALLEST_SELECTION
            && rect.h >= SMALLEST_SELECTION
    }

    #[test]
    fn every_handle_is_found_at_its_own_center() {
        for handle in HANDLES {
            assert_eq!(
                Grip::at(RECT, handle.center(RECT), GRIP_REACH),
                Some(handle)
            );
        }
        assert_eq!(Grip::at(RECT, RECT.center(), GRIP_REACH), Some(Grip::Whole));
        assert_eq!(Grip::at(RECT, (60.0, 120.0), GRIP_REACH), None);
        assert_eq!(Grip::at(RECT, (200.0, 200.0), GRIP_REACH), None);
    }

    #[test]
    fn a_tiny_selection_can_still_be_moved_from_its_middle() {
        let tiny = CaptureRect {
            w: SMALLEST_SELECTION,
            h: SMALLEST_SELECTION,
            ..RECT
        };
        assert_eq!(Grip::at(tiny, tiny.center(), GRIP_REACH), Some(Grip::Whole));
        for handle in HANDLES {
            assert_eq!(
                Grip::at(tiny, handle.center(tiny), GRIP_REACH),
                Some(handle)
            );
        }
    }

    #[test]
    fn a_corner_moves_its_two_sides_and_an_edge_moves_one() {
        let corner = Held {
            grip: HANDLES[4],
            from: RECT,
            at: (300.0, 180.0),
        };
        assert_eq!(
            corner.dragged_to((340.0, 200.0), BOUNDS),
            CaptureRect {
                w: 240.0,
                h: 120.0,
                ..RECT
            }
        );
        let left = Held {
            grip: HANDLES[7],
            from: RECT,
            at: (100.0, 130.0),
        };
        assert_eq!(
            left.dragged_to((60.0, 400.0), BOUNDS),
            CaptureRect {
                x: 60.0,
                w: 240.0,
                ..RECT
            }
        );
    }

    #[test]
    fn a_handle_dragged_past_the_other_side_turns_the_selection_over() {
        let right = Held {
            grip: HANDLES[3],
            from: RECT,
            at: (300.0, 130.0),
        };
        assert_eq!(
            right.dragged_to((40.0, 130.0), BOUNDS),
            CaptureRect {
                x: 40.0,
                w: 60.0,
                ..RECT
            }
        );
    }

    #[test]
    fn no_drag_leaves_the_page_or_shrinks_a_selection_away() {
        let grips = HANDLES.into_iter().chain([Grip::Whole]);
        let steps = [-900.0, -200.0, -100.0, -3.0, 0.0, 3.0, 100.0, 200.0, 900.0];
        for grip in grips {
            for dx in steps {
                for dy in steps {
                    let at = grip.center(RECT);
                    let held = Held {
                        grip,
                        from: RECT,
                        at,
                    };
                    let rect = held.dragged_to((at.0 + dx, at.1 + dy), BOUNDS);
                    assert!(inside(rect), "{grip:?} by {dx}, {dy} gave {rect:?}");
                    if grip == Grip::Whole {
                        assert_eq!((rect.w, rect.h), (RECT.w, RECT.h));
                    }
                }
            }
        }
    }

    #[test]
    fn a_block_that_is_adjusted_becomes_an_area() {
        let mut selection = Selection {
            rect: RECT,
            bounds: BOUNDS,
            block: true,
            held: None,
        };
        assert!(!selection.press((10.0, 10.0), GRIP_REACH));
        assert!(selection.press(RECT.center(), GRIP_REACH));
        selection.move_to(RECT.center());
        assert!(selection.block);
        selection.move_to((250.0, 130.0));
        assert!(!selection.block);
        assert_eq!(selection.rect.x, 150.0);
    }
}
