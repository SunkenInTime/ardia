#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GestureAction {
    pub command: &'static str,
    pub title: &'static str,
    pub telemetry: &'static str,
    pub field: &'static str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Point { x, y }
    }
}

pub const STEP_DISTANCE: f64 = 24.0;
pub const MAX_STROKES: usize = 2;
pub const DOMINANCE: f64 = 1.5;
pub const STRAYING_DISTANCE: f64 = 2.0 * STEP_DISTANCE;

use Direction::{Down, Left, Right, Up};

pub const ACTIONS: &[(&[Direction], GestureAction)] = &[
    (
        &[Left],
        GestureAction {
            command: "back",
            title: "Back",
            telemetry: "back",
            field: "mouse_gesture_runs_back",
        },
    ),
    (
        &[Right],
        GestureAction {
            command: "forward",
            title: "Forward",
            telemetry: "forward",
            field: "mouse_gesture_runs_forward",
        },
    ),
    (
        &[Up, Down],
        GestureAction {
            command: "reload",
            title: "Reload",
            telemetry: "reload",
            field: "mouse_gesture_runs_reload",
        },
    ),
    (
        &[Down, Right],
        GestureAction {
            command: "closeTab",
            title: "Close Tab",
            telemetry: "close_tab",
            field: "mouse_gesture_runs_close_tab",
        },
    ),
    (
        &[Left, Up],
        GestureAction {
            command: "reopenClosedTab",
            title: "Reopen Closed Tab",
            telemetry: "reopen_closed_tab",
            field: "mouse_gesture_runs_reopen_closed_tab",
        },
    ),
    (
        &[Right, Up],
        GestureAction {
            command: "newTab",
            title: "New Tab",
            telemetry: "new_tab",
            field: "mouse_gesture_runs_new_tab",
        },
    ),
    (
        &[Up, Left],
        GestureAction {
            command: "previousTab",
            title: "Previous Tab",
            telemetry: "previous_tab",
            field: "mouse_gesture_runs_previous_tab",
        },
    ),
    (
        &[Up, Right],
        GestureAction {
            command: "nextTab",
            title: "Next Tab",
            telemetry: "next_tab",
            field: "mouse_gesture_runs_next_tab",
        },
    ),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Strokes {
    points: Vec<Point>,
    directions: Vec<Direction>,
    is_gesture: bool,
    strayed: bool,
    anchor: Point,
}

impl Strokes {
    pub fn new(start: Point) -> Self {
        Strokes {
            points: vec![start],
            directions: Vec::new(),
            is_gesture: false,
            strayed: false,
            anchor: start,
        }
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    pub fn directions(&self) -> &[Direction] {
        &self.directions
    }

    pub fn is_gesture(&self) -> bool {
        self.is_gesture
    }

    pub fn strayed(&self) -> bool {
        self.strayed
    }

    pub fn action(&self) -> Option<GestureAction> {
        if self.strayed || self.directions.len() > MAX_STROKES {
            return None;
        }
        ACTIONS
            .iter()
            .find(|(shape, _)| *shape == self.directions.as_slice())
            .map(|(_, action)| *action)
    }

    pub fn add(&mut self, point: Point) -> bool {
        if !point.x.is_finite() || !point.y.is_finite() || self.points.last() == Some(&point) {
            return false;
        }
        self.points.push(point);
        let dx = point.x - self.anchor.x;
        let dy = point.y - self.anchor.y;
        let major = dx.abs().max(dy.abs());
        let minor = dx.abs().min(dy.abs());
        if major < STEP_DISTANCE {
            return true;
        }
        self.is_gesture = true;
        if major < DOMINANCE * minor {
            if !self.directions.is_empty() && major >= STRAYING_DISTANCE {
                self.strayed = true;
            }
            return true;
        }
        self.anchor = point;
        let direction = if dx.abs() >= dy.abs() {
            if dx < 0.0 { Left } else { Right }
        } else if dy > 0.0 {
            Up
        } else {
            Down
        };
        if self.directions.last() != Some(&direction) {
            self.directions.push(direction);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strokes(moves: &[(f64, f64)]) -> Strokes {
        let start = Point::new(500.0, 500.0);
        let mut strokes = Strokes::new(start);
        let mut point = start;
        for (dx, dy) in moves {
            for _ in 0..10 {
                point = Point::new(point.x + dx / 10.0, point.y + dy / 10.0);
                strokes.add(point);
            }
        }
        strokes
    }

    fn through(points: &[(f64, f64)]) -> Strokes {
        let mut strokes = Strokes::new(Point::new(0.0, 0.0));
        for (x, y) in points {
            strokes.add(Point::new(*x, *y));
        }
        strokes
    }

    fn command(strokes: &Strokes) -> Option<&'static str> {
        strokes.action().map(|action| action.command)
    }

    #[test]
    fn a_jitter_shorter_than_a_step_is_no_gesture_so_the_right_click_stays_a_click() {
        let jitter = strokes(&[(6.0, -4.0), (-3.0, 9.0)]);
        assert!(!jitter.is_gesture());
        assert_eq!(jitter.action(), None);
    }

    #[test]
    fn one_straight_stroke_left_goes_back_and_right_goes_forward() {
        assert_eq!(command(&strokes(&[(-120.0, 8.0)])), Some("back"));
        assert_eq!(command(&strokes(&[(140.0, -10.0)])), Some("forward"));
    }

    #[test]
    fn up_is_toward_the_top_of_the_screen_in_appkit_coordinates() {
        assert_eq!(
            command(&strokes(&[(0.0, 100.0), (0.0, -100.0)])),
            Some("reload")
        );
        assert_eq!(
            command(&strokes(&[(0.0, 100.0), (-100.0, 0.0)])),
            Some("previousTab")
        );
        assert_eq!(
            command(&strokes(&[(0.0, 100.0), (100.0, 0.0)])),
            Some("nextTab")
        );
    }

    #[test]
    fn two_stroke_gestures_match_edges_defaults() {
        assert_eq!(
            command(&strokes(&[(0.0, -100.0), (100.0, 0.0)])),
            Some("closeTab")
        );
        assert_eq!(
            command(&strokes(&[(-100.0, 0.0), (0.0, 100.0)])),
            Some("reopenClosedTab")
        );
        assert_eq!(
            command(&strokes(&[(100.0, 0.0), (0.0, 100.0)])),
            Some("newTab")
        );
    }

    #[test]
    fn a_wobbly_line_stays_one_stroke() {
        let wobbly = strokes(&[(-60.0, 15.0), (-60.0, -15.0), (-60.0, 10.0)]);
        assert_eq!(wobbly.directions(), [Left]);
        assert_eq!(wobbly.action().map(|a| a.title), Some("Back"));
    }

    #[test]
    fn a_nearly_straight_diagonal_never_turns_into_two_strokes() {
        let diagonal = through(&[(24.0, 23.0), (47.0, 47.0), (71.0, 70.0)]);
        assert!(diagonal.is_gesture());
        assert!(diagonal.directions().is_empty());
        assert_eq!(diagonal.action(), None);
    }

    #[test]
    fn a_diagonal_tail_after_a_gesture_cancels_it() {
        let tail = through(&[(0.0, -48.0), (48.0, -48.0), (72.0, -24.0), (96.0, 0.0)]);
        assert_eq!(tail.directions(), [Down, Right]);
        assert!(tail.strayed());
        assert_eq!(tail.action(), None);
    }

    #[test]
    fn a_coalesced_diagonal_tail_cancels_as_several_small_samples_do() {
        let coarse = through(&[(0.0, -48.0), (48.0, -48.0), (96.0, 0.0)]);
        let fine = through(&[(0.0, -48.0), (48.0, -48.0), (72.0, -24.0), (96.0, 0.0)]);
        let uneven = through(&[(0.0, -48.0), (48.0, -48.0), (84.0, -12.0), (96.0, 0.0)]);
        assert_eq!(coarse.directions(), fine.directions());
        assert_eq!(coarse.directions(), uneven.directions());
        assert_eq!(coarse.action(), None);
        assert_eq!(coarse.action(), fine.action());
        assert_eq!(uneven.action(), None);
    }

    #[test]
    fn one_rounded_corner_still_makes_the_gesture() {
        let corner = through(&[(0.0, -48.0), (24.0, -72.0), (72.0, -72.0), (120.0, -72.0)]);
        assert_eq!(corner.directions(), [Down, Right]);
        assert!(!corner.strayed());
        assert_eq!(command(&corner), Some("closeTab"));
    }

    #[test]
    fn a_step_counts_only_when_its_major_axis_is_half_again_its_minor() {
        let just_over = through(&[(-30.0, 20.0)]);
        assert_eq!(just_over.directions(), [Left]);
        let just_under = through(&[(-29.0, 20.0)]);
        assert!(just_under.is_gesture());
        assert!(just_under.directions().is_empty());
        assert!(!through(&[(-23.9, 0.0)]).is_gesture());
        assert!(through(&[(-24.0, 0.0)]).is_gesture());
    }

    #[test]
    fn a_stroke_that_leans_under_a_third_of_an_axis_still_counts() {
        assert_eq!(command(&strokes(&[(-120.0, 40.0)])), Some("back"));
        assert_eq!(
            command(&strokes(&[(0.0, -100.0), (100.0, -30.0)])),
            Some("closeTab")
        );
    }

    #[test]
    fn a_shape_with_no_action_or_too_many_strokes_runs_nothing_but_is_still_a_gesture() {
        let unknown = strokes(&[(0.0, -100.0), (0.0, 100.0)]);
        assert!(unknown.is_gesture());
        assert_eq!(unknown.action(), None);
        let too_long = strokes(&[(0.0, -100.0), (100.0, 0.0), (0.0, 100.0)]);
        assert!(too_long.is_gesture());
        assert_eq!(too_long.action(), None);
    }

    #[test]
    fn the_trail_keeps_every_distinct_point_from_the_press() {
        let mut trail = Strokes::new(Point::new(0.0, 0.0));
        assert!(trail.add(Point::new(5.0, 0.0)));
        assert!(!trail.add(Point::new(5.0, 0.0)));
        assert!(!trail.add(Point::new(f64::NAN, 0.0)));
        assert_eq!(trail.points(), [Point::new(0.0, 0.0), Point::new(5.0, 0.0)]);
    }

    #[test]
    fn every_action_has_its_own_telemetry_name_and_counter() {
        let names: std::collections::HashSet<_> =
            ACTIONS.iter().map(|(_, a)| a.telemetry).collect();
        assert_eq!(names.len(), ACTIONS.len());
        for (_, action) in ACTIONS {
            assert_eq!(
                action.field,
                format!("mouse_gesture_runs_{}", action.telemetry)
            );
        }
        let telemetry: Vec<&str> = ACTIONS.iter().map(|(_, a)| a.telemetry).collect();
        assert_eq!(
            telemetry,
            [
                "back",
                "forward",
                "reload",
                "close_tab",
                "reopen_closed_tab",
                "new_tab",
                "previous_tab",
                "next_tab"
            ]
        );
    }

    #[test]
    fn every_action_names_a_real_command() {
        for (_, action) in ACTIONS {
            assert!(
                state::commands::Command::parse_id(action.command).is_some(),
                "{}",
                action.command
            );
        }
    }
}
