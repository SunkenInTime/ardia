use engine::{EngineEvent, EventBus, PageScrollAck, ViewToken};
use gpui::ScrollPhase;
use state::{TabId, WindowId};
use ui::window::swipe_overlay::PageSwipe;
use ui::window::swipe_tracker::{
    Availability, Handled, Outcome, ScrollInput, SwipeBegin, SwipeLookup, SwipeTracker,
};

const PAGE: u64 = 7;
const LENGTH: u32 = 6;

#[derive(Clone, Copy, Debug)]
enum Step {
    Finger(ScrollPhase, f32),
    Begin,
    Update(u64, bool),
    Overscroll,
}

const STEPS: [Step; 8] = [
    Step::Finger(ScrollPhase::Began, 0.0),
    Step::Finger(ScrollPhase::Changed, 90.0),
    Step::Finger(ScrollPhase::Ended, 0.0),
    Step::Begin,
    Step::Update(PAGE, true),
    Step::Update(PAGE, false),
    Step::Update(8, false),
    Step::Overscroll,
];

struct Page;

impl SwipeLookup for Page {
    fn begin(&mut self) -> Option<SwipeBegin> {
        Some(SwipeBegin {
            window: WindowId::new("w"),
            tab: TabId::new("t"),
            page: Some(PAGE),
        })
    }

    fn system_swipe(&self) -> bool {
        true
    }

    fn take_swipes(&mut self, _: u64) -> bool {
        true
    }

    fn availability(&self, _: &WindowId, _: &TabId) -> Availability {
        Availability {
            back: true,
            forward: false,
            allows_vertical: false,
        }
    }
}

type Answer = (Handled, Vec<(WindowId, PageSwipe)>, Option<Outcome>);

fn follow(tracker: &mut SwipeTracker, step: Step, at: u32) -> Answer {
    let mut handled = Handled::default();
    match step {
        Step::Finger(phase, dx) => {
            let input = ScrollInput {
                phase,
                momentum: ScrollPhase::None,
                dx,
                dy: 0.0,
                precise: true,
                time: f64::from(at) * 0.008,
            };
            handled = tracker.scroll(input, &mut Page);
        }
        Step::Begin => tracker.renderer_acked(PAGE, true, false),
        Step::Update(view, consumed) => tracker.renderer_acked(view, false, consumed),
        Step::Overscroll => tracker.renderer_overscrolled(PAGE, true),
    }
    let settled = tracker.settle(&mut Page);
    (handled, settled, tracker.take_outcome())
}

fn ack(step: Step) -> Option<EngineEvent> {
    let (view, ack, consumed) = match step {
        Step::Begin => (PAGE, PageScrollAck::Begin, false),
        Step::Update(view, consumed) => (view, PageScrollAck::Update, consumed),
        Step::Finger(..) | Step::Overscroll => return None,
    };
    Some(EngineEvent::PageScroll {
        view: ViewToken::from_raw(view)?,
        ack,
        consumed,
    })
}

#[test]
fn a_swipe_ends_the_same_with_only_the_scroll_acks_the_event_queue_keeps() {
    let (mut left_out, mut swipes) = (0, 0);
    for order in 0..STEPS.len().pow(LENGTH) {
        let bus = EventBus::new();
        let queue = bus.subscribe();
        let (mut every, mut kept) = (SwipeTracker::default(), SwipeTracker::default());
        let mut rest = order;
        let mut differs = false;
        for at in 0..LENGTH {
            let step = STEPS[rest % STEPS.len()];
            rest /= STEPS.len();
            let delivered = ack(step).is_none_or(|event| {
                bus.publish(event);
                !queue.drain().is_empty()
            });
            let expected = follow(&mut every, step, at);
            if delivered {
                assert_eq!(follow(&mut kept, step, at), expected, "{order} at {at}");
            } else {
                differs = true;
                left_out += 1;
                assert_eq!(expected, (Handled::default(), Vec::new(), None));
            }
            swipes += usize::from(expected.0.emitted.is_some() || !expected.1.is_empty());
        }
        if differs {
            assert_eq!(format!("{kept:?}"), format!("{every:?}"), "{order}");
        }
    }
    assert!(left_out > 0 && swipes > 0);
}
