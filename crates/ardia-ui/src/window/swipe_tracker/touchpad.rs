use gpui::{TouchpadPhases, TouchpadSignal};

use super::{
    Availability, ScrollInput, SwipeBegin, SwipeLookup, SwipePhase, SwipeTracker, TabId, WindowId,
};

struct Shell;

impl SwipeLookup for Shell {
    fn begin(&mut self) -> Option<SwipeBegin> {
        Some(SwipeBegin {
            window: WindowId::default(),
            tab: TabId::default(),
            page: None,
        })
    }

    fn system_swipe(&self) -> bool {
        true
    }

    fn take_swipes(&mut self, _: u64) -> bool {
        false
    }

    fn availability(&self, _: &WindowId, _: &TabId) -> Availability {
        Availability {
            back: true,
            forward: true,
            allows_vertical: false,
        }
    }
}

pub(crate) fn signal_of(code: u8) -> TouchpadSignal {
    match code % 5 {
        0 => TouchpadSignal::Touch,
        1 => TouchpadSignal::Move,
        2 => TouchpadSignal::Lift,
        3 => TouchpadSignal::Rest,
        _ => TouchpadSignal::Cancel,
    }
}

fn accept(open: &mut bool, phase: SwipePhase) {
    match phase {
        SwipePhase::Began => {
            assert!(!*open);
            *open = true;
        }
        SwipePhase::Changed => assert!(*open),
        SwipePhase::Ended | SwipePhase::Cancelled => {
            assert!(*open);
            *open = false;
        }
        SwipePhase::Swipe => assert!(!*open),
        SwipePhase::Done => panic!("only the engine says that a swipe is done"),
    }
}

pub(crate) fn check(steps: &[(TouchpadSignal, i8, i8)]) {
    let mut phases = TouchpadPhases::default();
    let mut tracker = SwipeTracker::default();
    let mut shell = Shell;
    let mut open = false;
    for (index, &(signal, dx, dy)) in steps.iter().enumerate() {
        if let Some(phase) = phases.next(signal) {
            let moved = signal == TouchpadSignal::Move;
            let input = ScrollInput {
                phase: phase.gesture,
                momentum: phase.momentum,
                dx: if moved { f32::from(dx) } else { 0.0 },
                dy: if moved { f32::from(dy) } else { 0.0 },
                precise: true,
                time: index as f64 * 0.016,
            };
            let handled = tracker.scroll(input, &mut shell);
            for (_, swipe) in tracker.take_dropped().into_iter().chain(handled.emitted) {
                accept(&mut open, swipe.phase);
                assert!(swipe.distance.is_finite() && swipe.velocity.is_finite());
            }
            for (_, swipe) in tracker.settle(&mut shell) {
                accept(&mut open, swipe.phase);
            }
            assert_eq!(open, tracker.tracking());
        }
        if matches!(signal, TouchpadSignal::Rest | TouchpadSignal::Cancel) {
            assert!(!phases.active());
            assert!(!tracker.tracking(), "no swipe outlives the touchpad");
            assert!(!open);
        }
    }
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(6)]
fn touchpad_swipes_come_to_rest() {
    let codes: [u8; 4] = kani::any();
    let dx: [i8; 4] = kani::any();
    let dy: [i8; 4] = kani::any();
    let steps: [(TouchpadSignal, i8, i8); 5] = std::array::from_fn(|index| {
        if index < 4 {
            (signal_of(codes[index]), dx[index], dy[index])
        } else {
            (TouchpadSignal::Rest, 0, 0)
        }
    });
    check(&steps);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_touchpad_sequence_drives_the_shared_tracker_to_rest() {
        const LENGTH: u32 = 5;
        let deltas: [(i8, i8); 3] = [(24, 0), (-24, 0), (2, 30)];
        let kinds = 5 * deltas.len();
        for mut code in 0..kinds.pow(LENGTH) {
            let steps: Vec<_> = (0..LENGTH)
                .map(|_| {
                    let pick = code % kinds;
                    code /= kinds;
                    let (dx, dy) = deltas[pick / 5];
                    (signal_of(pick as u8), dx, dy)
                })
                .collect();
            check(&steps);
        }
    }

    #[test]
    fn a_two_finger_flick_navigates_once_on_every_desktop() {
        let mut steps: Vec<(TouchpadSignal, i8, i8)> = vec![(TouchpadSignal::Touch, 0, 0)];
        steps.extend([(TouchpadSignal::Move, 40, 0); 4]);
        steps.extend([
            (TouchpadSignal::Lift, 0, 0),
            (TouchpadSignal::Move, 20, 0),
            (TouchpadSignal::Rest, 0, 0),
        ]);
        let mut phases = TouchpadPhases::default();
        let mut tracker = SwipeTracker::default();
        let mut emitted = Vec::new();
        for (index, (signal, dx, _)) in steps.into_iter().enumerate() {
            let Some(phase) = phases.next(signal) else {
                continue;
            };
            let input = ScrollInput {
                phase: phase.gesture,
                momentum: phase.momentum,
                dx: f32::from(dx),
                dy: 0.0,
                precise: true,
                time: index as f64 * 0.016,
            };
            emitted.extend(tracker.scroll(input, &mut Shell).emitted);
        }
        let phases: Vec<_> = emitted.iter().map(|(_, swipe)| swipe.phase).collect();
        assert_eq!(phases.first(), Some(&SwipePhase::Began));
        assert_eq!(phases.last(), Some(&SwipePhase::Ended));
        assert_eq!(
            phases
                .iter()
                .filter(|phase| **phase == SwipePhase::Ended)
                .count(),
            1
        );
        assert!(!tracker.tracking());
    }
}
