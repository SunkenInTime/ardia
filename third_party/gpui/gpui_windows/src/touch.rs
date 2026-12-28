use std::cell::{Cell, RefCell};
use std::time::Duration;

use collections::HashMap;
use gpui::{
    GestureTuning, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, TouchEvent, TouchId, TouchPhase,
};

struct Finger {
    touch: TouchId,
    landed: Point<Pixels>,
    since_ms: u32,
    at: Point<Pixels>,
    alone: bool,
    taken: bool,
    strayed: bool,
}

impl Finger {
    fn input(&self, phase: TouchPhase) -> PlatformInput {
        PlatformInput::Touch(TouchEvent {
            id: self.touch,
            phase,
            position: self.at,
            ..Default::default()
        })
    }

    fn menu_under(&self) -> [PlatformInput; 3] {
        let position = self.landed;
        [
            self.input(TouchPhase::Cancelled),
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Right,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Right,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
        ]
    }
}

#[derive(Default)]
pub(crate) struct Fingers {
    down: RefCell<HashMap<u32, Finger>>,
    begun: Cell<u64>,
    tuning: GestureTuning,
}

impl Fingers {
    pub(crate) fn lands(&self, pointer: u32, at: Point<Pixels>, now_ms: u32) -> PlatformInput {
        self.begun.set(self.begun.get() + 1);
        let mut down = self.down.borrow_mut();
        for other in down.values_mut() {
            other.alone = false;
        }
        let finger = Finger {
            touch: TouchId(self.begun.get()),
            landed: at,
            since_ms: now_ms,
            at,
            alone: down.is_empty(),
            taken: false,
            strayed: false,
        };
        let input = finger.input(TouchPhase::Started);
        down.insert(pointer, finger);
        input
    }

    pub(crate) fn taken(&self, pointer: u32) {
        if let Some(finger) = self.down.borrow_mut().get_mut(&pointer) {
            finger.taken = true;
        }
    }

    pub(crate) fn moves(&self, pointer: u32, at: Point<Pixels>) -> Option<PlatformInput> {
        let mut down = self.down.borrow_mut();
        let finger = down.get_mut(&pointer).filter(|finger| finger.at != at)?;
        finger.at = at;
        finger.strayed |= (at - finger.landed).magnitude() > f64::from(self.tuning.touch_slop);
        Some(finger.input(TouchPhase::Moved))
    }

    pub(crate) fn lifts(&self, pointer: u32, at: Point<Pixels>, now_ms: u32) -> Vec<PlatformInput> {
        let mut inputs: Vec<PlatformInput> = self.moves(pointer, at).into_iter().collect();
        let Some(finger) = self.down.borrow_mut().remove(&pointer) else {
            return inputs;
        };
        let held = finger.alone
            && !finger.taken
            && !finger.strayed
            && Duration::from_millis(now_ms.wrapping_sub(finger.since_ms).into())
                >= self.tuning.long_press_duration;
        if held {
            inputs.extend(finger.menu_under());
        } else {
            inputs.push(finger.input(TouchPhase::Ended));
        }
        inputs
    }

    pub(crate) fn lost(&self, pointer: u32) -> Option<PlatformInput> {
        let finger = self.down.borrow_mut().remove(&pointer)?;
        Some(finger.input(TouchPhase::Cancelled))
    }

    pub(crate) fn follows(&self, pointer: u32) -> bool {
        self.down.borrow().contains_key(&pointer)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px};

    use super::*;

    const HELD_MS: u32 = 500;

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    fn phase(input: Option<PlatformInput>) -> Option<(u64, TouchPhase, Point<Pixels>)> {
        match input? {
            PlatformInput::Touch(touch) => Some((touch.id.0, touch.phase, touch.position)),
            other => panic!("{other:?} is no touch"),
        }
    }

    fn opens_a_menu(inputs: &[PlatformInput], under: Point<Pixels>) -> bool {
        matches!(
            inputs,
            [
                PlatformInput::Touch(touch),
                PlatformInput::MouseDown(down),
                PlatformInput::MouseUp(up),
            ] if touch.phase == TouchPhase::Cancelled
                && down.button == MouseButton::Right
                && up.button == MouseButton::Right
                && down.position == under
        )
    }

    #[test]
    fn a_finger_is_followed_from_landing_to_lifting_and_its_number_never_comes_back() {
        let (fingers, now) = (Fingers::default(), 0);
        assert!(fingers.moves(7, at(1., 1.)).is_none());
        assert_eq!(
            phase(Some(fingers.lands(7, at(1., 1.), now))),
            Some((1, TouchPhase::Started, at(1., 1.)))
        );
        assert_eq!(phase(fingers.moves(7, at(1., 1.))), None);
        assert_eq!(
            phase(fingers.moves(7, at(1., 40.))),
            Some((1, TouchPhase::Moved, at(1., 40.)))
        );
        fingers.lands(8, at(9., 9.), now);
        assert_eq!(
            phase(fingers.lifts(7, at(1., 40.), now + HELD_MS).pop()),
            Some((1, TouchPhase::Ended, at(1., 40.)))
        );
        assert_eq!(
            phase(fingers.lost(8)),
            Some((2, TouchPhase::Cancelled, at(9., 9.)))
        );
        assert!(!fingers.follows(8) && fingers.lifts(8, at(9., 9.), now).is_empty());
        assert_eq!(phase(Some(fingers.lands(7, at(0., 0.), now))).unwrap().0, 3);
    }

    #[test]
    fn where_a_finger_lifts_counts_as_its_last_move() {
        let fingers = Fingers::default();
        fingers.lands(1, at(50., 50.), 0);
        let lifted = fingers.lifts(1, at(50., 80.), HELD_MS);
        let phases: Vec<_> = lifted.into_iter().map(|input| phase(Some(input))).collect();
        assert_eq!(
            phases,
            [
                Some((1, TouchPhase::Moved, at(50., 80.))),
                Some((1, TouchPhase::Ended, at(50., 80.))),
            ],
            "a flick that ends far away scrolls and opens no menu"
        );
    }

    #[test]
    fn only_a_lone_finger_that_rested_in_place_opens_a_menu_when_it_lifts() {
        let (fingers, now) = (Fingers::default(), u32::MAX - 100);
        let landed = at(50., 50.);
        for (moved, rested, opens) in [
            (at(54., 47.), HELD_MS, true),
            (at(54., 47.), HELD_MS - 1, false),
            (at(50., 59.), HELD_MS, false),
            (at(56., 56.), HELD_MS, false),
        ] {
            fingers.lands(1, landed, now);
            fingers.moves(1, moved);
            fingers.moves(1, landed);
            let lifted = fingers.lifts(1, landed, now.wrapping_add(rested));
            assert_eq!(opens_a_menu(&lifted, landed), opens, "{moved:?} {rested:?}");
            assert_eq!(lifted.len(), if opens { 3 } else { 1 });
        }
        fingers.lands(1, landed, now);
        fingers.lands(2, at(5., 5.), now);
        for (finger, at) in [(1, landed), (2, at(5., 5.))] {
            assert_eq!(
                fingers.lifts(finger, at, now.wrapping_add(HELD_MS)).len(),
                1,
                "two fingers"
            );
        }
        fingers.lands(3, landed, now);
        fingers.taken(3);
        assert_eq!(
            fingers.lifts(3, landed, now.wrapping_add(HELD_MS)).len(),
            1,
            "a finger that stopped a list"
        );
    }
}
