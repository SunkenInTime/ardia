use std::{cell::Cell, rc::Rc};

use crate::{
    Context, ExternalItems, ExternalPaths, FileDropEvent, InputEvent as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Point, Render, Styled as _, TestAppContext, Window,
    div, point, px,
};

const TAKES: Point<Pixels> = point(px(50.), px(50.));
const REFUSES: Point<Pixels> = point(px(150.), px(50.));
const NOTHING: Point<Pixels> = point(px(250.), px(50.));
const PLACES: [Point<Pixels>; 3] = [TAKES, REFUSES, NOTHING];

struct Board {
    dropped: Rc<Cell<usize>>,
    behind: Rc<Cell<usize>>,
}

impl Render for Board {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let place = |left: f32| div().absolute().left(px(left)).top(px(0.)).size(px(100.));
        let dropped = self.dropped.clone();
        let refused = self.dropped.clone();
        let own = self.dropped.clone();
        let behind = self.behind.clone();
        div()
            .size_full()
            .child(
                place(0.)
                    .on_drop(move |_: &ExternalPaths, _, _| dropped.set(dropped.get() + 1))
                    .on_drop(move |_: &(), _, _| own.set(own.get() + 1)),
            )
            .child(
                place(100.)
                    .on_drop(move |_: &ExternalPaths, _, _| behind.set(behind.get() + 1))
                    .child(
                        div()
                            .size_full()
                            .can_drop(|_, _, _| false)
                            .on_drop(move |_: &ExternalPaths, _, _| refused.set(refused.get() + 1)),
                    ),
            )
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Enter(Point<Pixels>),
    Over(Point<Pixels>),
    Release(Point<Pixels>),
    Leave,
}

impl Step {
    fn all() -> Vec<Self> {
        let at = |step: fn(Point<Pixels>) -> Self| PLACES.map(step);
        [at(Self::Enter), at(Self::Over), at(Self::Release)]
            .concat()
            .into_iter()
            .chain([Self::Leave])
            .collect()
    }

    fn event(self) -> FileDropEvent {
        match self {
            Self::Enter(position) => FileDropEvent::Entered {
                position,
                paths: files(),
            },
            Self::Over(position) => FileDropEvent::Pending { position },
            Self::Release(position) => FileDropEvent::Submit { position },
            Self::Leave => FileDropEvent::Exited,
        }
    }
}

fn files() -> ExternalPaths {
    ExternalPaths(["/tmp/dropped".into()].into_iter().collect())
}

#[crate::test]
fn the_answer_is_what_the_view_does_with_the_drop(cx: &mut TestAppContext) {
    const LONGEST: u32 = 4;
    let dropped = Rc::new(Cell::new(0));
    let behind = Rc::new(Cell::new(0));
    let (_, cx) = cx.add_window_view({
        let (dropped, behind) = (dropped.clone(), behind.clone());
        move |_, _| Board { dropped, behind }
    });
    let steps = Step::all();
    let walks = (1..=LONGEST)
        .flat_map(|length| (0..steps.len().pow(length)).map(move |walk| (length, walk)));
    cx.update(|window, cx| {
        for (length, mut walk) in walks {
            window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
            let mut carried = false;
            let mut told = Vec::new();
            for _ in 0..length {
                let step = steps[walk % steps.len()];
                walk /= steps.len();
                told.push(step);
                let before = dropped.get();
                let taken = !window
                    .dispatch_event(step.event().to_platform_input(), cx)
                    .propagate;
                let (takes, lands) = match step {
                    Step::Enter(at) => {
                        carried = true;
                        (at == TAKES, false)
                    }
                    Step::Over(at) => (carried && at == TAKES, false),
                    Step::Release(at) => {
                        let lands = carried && at == TAKES;
                        carried = false;
                        (lands, lands)
                    }
                    Step::Leave => {
                        carried = false;
                        assert!(!cx.has_active_drag(), "{told:?}");
                        continue;
                    }
                };
                assert_eq!(taken, takes, "the answer after {told:?}");
                assert_eq!(dropped.get() - before, usize::from(lands), "{told:?}");
                assert_eq!(cx.has_active_drag(), carried, "{told:?}");
            }
        }
    });
    assert!(dropped.get() > 0);
    assert_eq!(behind.get(), 0, "a refused drop never falls through");
}

#[crate::test]
fn a_view_is_asked_only_for_what_it_takes(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Board {
        dropped: Rc::default(),
        behind: Rc::default(),
    });
    cx.update(|window, cx| {
        let words = ExternalItems::from_drag([], Some("some words".into()), false).expect("text");
        for event in [
            FileDropEvent::ItemsEntered {
                position: TAKES,
                items: words,
            },
            FileDropEvent::Pending { position: TAKES },
            FileDropEvent::Submit { position: TAKES },
        ] {
            let result = window.dispatch_event(event.clone().to_platform_input(), cx);
            assert!(result.propagate, "nothing there takes text: {event:?}");
        }
        assert!(!cx.has_active_drag());
    });
}

#[crate::test]
fn a_drag_of_the_app_itself_is_always_taken(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Board {
        dropped: Rc::default(),
        behind: Rc::default(),
    });
    cx.update(|window, cx| {
        for position in PLACES {
            let drag = ExternalItems::from_drag([], Some("own".into()), false).expect("text");
            let mut drag = drag.into_drag(position, cx);
            drag.value = std::sync::Arc::new(());
            cx.active_drag = Some(drag);
            for event in [
                FileDropEvent::Entered {
                    position,
                    paths: files(),
                },
                FileDropEvent::Pending { position },
                FileDropEvent::Submit { position },
            ] {
                let result = window.dispatch_event(event.to_platform_input(), cx);
                assert!(!result.propagate, "the app's own views end its drags");
            }
        }
    });
}
