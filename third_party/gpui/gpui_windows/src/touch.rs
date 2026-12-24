use std::cell::{Cell, RefCell};

use collections::HashMap;
use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point, TouchEvent,
    TouchId, TouchPhase, px,
};

/// How long a finger rests in place before it opens the menu a right click
/// would, as Windows does for programs that leave touches to it.
pub(crate) const HOLD_MILLISECONDS: u32 = 500;
const HOLD_SLOP: f32 = 10.;

struct Finger {
    touch: TouchId,
    landed: Point<Pixels>,
    at: Point<Pixels>,
    strayed: bool,
    /// The app no longer follows this finger, because it opened a menu.
    spent: bool,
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
}

#[derive(Default)]
pub(crate) struct Fingers {
    down: RefCell<HashMap<u32, Finger>>,
    begun: Cell<u64>,
}

impl Fingers {
    /// Whether the hold timer should run after this finger landed.
    pub(crate) fn lands(&self, pointer: u32, at: Point<Pixels>) -> (PlatformInput, bool) {
        self.begun.set(self.begun.get() + 1);
        let finger = Finger {
            touch: TouchId(self.begun.get()),
            landed: at,
            at,
            strayed: false,
            spent: false,
        };
        let input = finger.input(TouchPhase::Started);
        let mut down = self.down.borrow_mut();
        down.insert(pointer, finger);
        (input, down.len() == 1)
    }

    pub(crate) fn moves(&self, pointer: u32, at: Point<Pixels>) -> Option<PlatformInput> {
        let mut down = self.down.borrow_mut();
        let finger = down.get_mut(&pointer).filter(|finger| !finger.spent)?;
        if finger.at == at {
            return None;
        }
        finger.at = at;
        let far = |from: Pixels, to: Pixels| (from - to).abs() > px(HOLD_SLOP);
        finger.strayed |= far(finger.landed.x, at.x) || far(finger.landed.y, at.y);
        Some(finger.input(TouchPhase::Moved))
    }

    pub(crate) fn lifts(&self, pointer: u32, canceled: bool) -> Option<PlatformInput> {
        let finger = self.down.borrow_mut().remove(&pointer)?;
        (!finger.spent).then(|| {
            finger.input(if canceled {
                TouchPhase::Cancelled
            } else {
                TouchPhase::Ended
            })
        })
    }

    pub(crate) fn follows(&self, pointer: u32) -> bool {
        self.down.borrow().contains_key(&pointer)
    }

    /// A lone finger that stayed in place opens the menu under it.
    pub(crate) fn held(&self) -> Option<[PlatformInput; 3]> {
        let mut down = self.down.borrow_mut();
        if down.len() != 1 {
            return None;
        }
        let finger = down.values_mut().next()?;
        if finger.strayed || finger.spent {
            return None;
        }
        finger.spent = true;
        let position = finger.landed;
        Some([
            finger.input(TouchPhase::Cancelled),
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
        ])
    }
}

#[cfg(test)]
mod tests {
    use gpui::point;

    use super::*;

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    fn phase(input: Option<PlatformInput>) -> Option<(u64, TouchPhase, Point<Pixels>)> {
        match input? {
            PlatformInput::Touch(touch) => Some((touch.id.0, touch.phase, touch.position)),
            other => panic!("{other:?} is no touch"),
        }
    }

    #[test]
    fn a_finger_is_followed_from_landing_to_lifting_and_its_number_never_comes_back() {
        let fingers = Fingers::default();
        assert_eq!(fingers.moves(7, at(1., 1.)).map(|_| ()), None);
        let (started, alone) = fingers.lands(7, at(1., 1.));
        assert!(alone);
        assert_eq!(
            phase(Some(started)),
            Some((1, TouchPhase::Started, at(1., 1.)))
        );
        assert_eq!(phase(fingers.moves(7, at(1., 1.))), None);
        assert_eq!(
            phase(fingers.moves(7, at(1., 40.))),
            Some((1, TouchPhase::Moved, at(1., 40.)))
        );
        assert!(!fingers.lands(8, at(9., 9.)).1, "a second finger");
        assert_eq!(
            phase(fingers.lifts(7, false)),
            Some((1, TouchPhase::Ended, at(1., 40.)))
        );
        assert_eq!(
            phase(fingers.lifts(8, true)),
            Some((2, TouchPhase::Cancelled, at(9., 9.)))
        );
        assert_eq!(phase(Some(fingers.lands(7, at(0., 0.)).0)).unwrap().0, 3);
    }

    #[test]
    fn only_a_lone_finger_that_stays_put_opens_a_menu_and_then_does_nothing_more() {
        let fingers = Fingers::default();
        fingers.lands(1, at(50., 50.));
        fingers.moves(1, at(54., 47.));
        let [cancelled, down, up] = fingers.held().expect("a hold");
        assert_eq!(phase(Some(cancelled)).unwrap().1, TouchPhase::Cancelled);
        assert!(matches!(
            (down, up),
            (PlatformInput::MouseDown(down), PlatformInput::MouseUp(up))
                if down.button == MouseButton::Right
                    && up.button == MouseButton::Right
                    && down.position == at(50., 50.)
        ));
        assert!(fingers.held().is_none());
        assert!(fingers.moves(1, at(90., 90.)).is_none());
        assert!(fingers.follows(1));
        assert!(fingers.lifts(1, false).is_none());
        assert!(!fingers.follows(1));

        fingers.lands(2, at(50., 50.));
        fingers.moves(2, at(50., 70.));
        fingers.moves(2, at(50., 50.));
        assert!(fingers.held().is_none(), "a scroll that came back");
        fingers.lifts(2, false);

        fingers.lands(3, at(0., 0.));
        fingers.lands(4, at(5., 5.));
        assert!(fingers.held().is_none(), "two fingers");
    }
}
