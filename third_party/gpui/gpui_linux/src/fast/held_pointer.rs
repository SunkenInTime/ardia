#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum HeldPointer {
    #[default]
    Inside,
    Left,
    OverPage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entered {
    SameWindow,
    ItsPage,
    Elsewhere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Enter {
    Fresh,
    KeepDragging,
    WaitOverPage,
    ExitThenFresh,
}

impl HeldPointer {
    pub(crate) fn left(&mut self, button_held: bool) -> bool {
        *self = match self {
            _ if !button_held => Self::Inside,
            Self::Inside | Self::Left | Self::OverPage => Self::Left,
        };
        *self == Self::Inside
    }

    pub(crate) fn entered(&mut self, entered: Entered) -> Enter {
        if *self == Self::Inside {
            return Enter::Fresh;
        }
        *self = Self::Inside;
        match entered {
            Entered::SameWindow => Enter::KeepDragging,
            Entered::ItsPage => {
                *self = Self::OverPage;
                Enter::WaitOverPage
            }
            Entered::Elsewhere => Enter::ExitThenFresh,
        }
    }

    pub(crate) fn batch_ended(&mut self) -> bool {
        let gone = *self == Self::Left;
        if gone {
            *self = Self::Inside;
        }
        gone
    }

    pub(crate) fn over_page(self) -> bool {
        self == Self::OverPage
    }

    pub(crate) fn ignores_button(self, ends_the_drag: bool) -> bool {
        self.over_page() && !ends_the_drag
    }

    pub(crate) fn released(&mut self) -> bool {
        std::mem::take(self) == Self::OverPage
    }
}

#[cfg(test)]
mod tests {
    use super::{Enter, Entered, HeldPointer};
    use std::collections::{HashSet, VecDeque};

    #[test]
    fn a_drag_onto_a_page_and_back_goes_on() {
        let mut pointer = HeldPointer::default();
        assert!(!pointer.left(true));
        assert_eq!(pointer.entered(Entered::ItsPage), Enter::WaitOverPage);
        assert!(!pointer.batch_ended(), "a page of the window isn't an exit");
        assert!(pointer.over_page());
        assert!(!pointer.left(true));
        assert_eq!(pointer.entered(Entered::SameWindow), Enter::KeepDragging);
        assert!(!pointer.released());
    }

    #[test]
    fn over_a_page_only_the_dragging_buttons_release_counts() {
        let mut pointer = HeldPointer::default();
        for ends_the_drag in [false, true] {
            assert!(
                !pointer.ignores_button(ends_the_drag),
                "the window has the pointer"
            );
        }
        pointer.left(true);
        pointer.entered(Entered::ItsPage);
        assert!(
            pointer.ignores_button(false),
            "a second button's press or release"
        );
        assert!(pointer.over_page(), "and the drag goes on");
        assert!(!pointer.ignores_button(true));
        assert!(pointer.released());
    }

    #[test]
    fn a_leave_without_a_held_button_exits_at_once() {
        let mut pointer = HeldPointer::default();
        assert!(pointer.left(false));
        assert_eq!(pointer.entered(Entered::ItsPage), Enter::Fresh);
    }

    #[test]
    fn no_order_of_events_loses_a_drag_or_leaves_one_behind() {
        let start = (HeldPointer::default(), false, false);
        let mut seen = HashSet::from([start]);
        let mut queue = VecDeque::from([start]);
        while let Some((pointer, held, focused)) = queue.pop_front() {
            let mut next = Vec::new();
            for entered in [Entered::SameWindow, Entered::ItsPage, Entered::Elsewhere] {
                let mut moved = pointer;
                let step = moved.entered(entered);
                match step {
                    Enter::KeepDragging | Enter::WaitOverPage => {
                        assert!(held && focused, "only a held drag goes on: {pointer:?}");
                        next.push((moved, true, true));
                    }
                    Enter::Fresh | Enter::ExitThenFresh => {
                        assert_eq!(moved, HeldPointer::Inside);
                        next.push((moved, false, entered == Entered::SameWindow));
                    }
                }
                if pointer != HeldPointer::Inside && entered != Entered::Elsewhere {
                    assert_ne!(step, Enter::Fresh, "the drag was dropped");
                }
            }
            if focused {
                let mut left = pointer;
                let exits = left.left(held);
                assert_eq!(exits, !held, "a held drag waits to see where it went");
                next.push((left, held && !exits, !exits));
            }
            let mut ended = pointer;
            let gone = ended.batch_ended();
            assert_ne!(ended, HeldPointer::Left, "no batch ends without an answer");
            next.push((ended, held && !gone, focused && !gone));
            if focused && !pointer.over_page() && pointer != HeldPointer::Left {
                next.push((pointer, true, true));
            }
            if held {
                let mut up = pointer;
                let over_page = up.released();
                assert_eq!(up, HeldPointer::Inside);
                next.push((up, false, focused && !over_page));
            }
            for state in next {
                assert!(
                    state.0 == HeldPointer::Inside || (state.1 && state.2),
                    "a finished drag leaves nothing behind: {state:?}"
                );
                if seen.insert(state) {
                    queue.push_back(state);
                }
            }
        }
        assert!(seen.contains(&(HeldPointer::OverPage, true, true)));
    }
}
