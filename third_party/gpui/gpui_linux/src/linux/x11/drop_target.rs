use std::sync::atomic::{AtomicU64, Ordering};

use gpui::{Pixels, Point};

use crate::linux::external_drop::{DropReader, DroppedPayload};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) window: u32,
    pub(super) kind: &'static str,
    pub(super) time: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wait {
    drag: u64,
    pub(super) request: Request,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Settled {
    pub(super) entered: Option<DroppedPayload>,
    pub(super) finished: Option<bool>,
}

#[cfg_attr(test, derive(Clone))]
#[derive(Debug)]
pub(crate) struct Xdnd {
    id: u64,
    pub(super) source: u32,
    pub(super) window: u32,
    pub(super) position: Point<Pixels>,
    pub(super) action: u32,
    reader: DropReader,
    asked: Option<Request>,
    time: u32,
    delivered: bool,
    dropped: bool,
    view_refuses: bool,
}

impl Xdnd {
    pub(super) fn new(source: u32, window: u32, offered: &[&str]) -> Self {
        static DRAGS: AtomicU64 = AtomicU64::new(0);
        Self {
            id: DRAGS.fetch_add(1, Ordering::Relaxed),
            source,
            window,
            position: Point::default(),
            action: 0,
            reader: DropReader::new(offered),
            asked: None,
            time: 0,
            delivered: false,
            dropped: false,
            view_refuses: false,
        }
    }

    pub(super) fn of(state: &mut Option<Self>, source: u32, window: u32) -> Option<&mut Self> {
        state
            .as_mut()
            .filter(|drag| drag.source == source && drag.window == window)
    }

    pub(super) fn moved(&mut self, time: u32) {
        self.time = time;
    }

    pub(super) fn drop_here(&mut self, time: u32) {
        self.time = time;
        self.dropped = true;
    }

    pub(super) fn refuses(&self) -> bool {
        self.reader.refuses() || self.view_refuses
    }

    pub(super) fn view_answered(&mut self, taken: bool) {
        self.view_refuses = self.delivered && !taken;
    }

    pub(super) fn dropped_and_waiting(&self) -> Option<Wait> {
        let request = self.asked.filter(|_| self.dropped)?;
        Some(Wait {
            drag: self.id,
            request,
        })
    }

    pub(super) fn gives_up(&mut self, wait: Wait) -> bool {
        self.id == wait.drag && self.takes(wait.request, || None)
    }

    pub(super) fn takes(&mut self, reply: Request, data: impl FnOnce() -> Option<Vec<u8>>) -> bool {
        if self.asked != Some(reply) {
            return false;
        }
        self.asked = None;
        self.reader.received(data().as_deref());
        true
    }

    pub(super) fn go_on(&mut self, mut ask: impl FnMut(Request) -> bool) -> Option<Settled> {
        while let Some(kind) = self.reader.start_next() {
            let request = Request {
                window: self.window,
                kind,
                time: self.time,
            };
            if ask(request) {
                self.asked = Some(request);
            } else {
                self.reader.received(None);
            }
        }
        self.reader.is_done().then(|| {
            let first = !std::mem::replace(&mut self.delivered, true);
            Settled {
                entered: first.then(|| self.reader.payload()).flatten(),
                finished: self.dropped.then(|| self.reader.is_usable()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug)]
    enum Step {
        Enters,
        EntersAnotherWindowWithNothing,
        Moves,
        Replies,
        RepliesToAnEarlierDrag,
        AnEarlierDragMovesDropsAndLeaves,
        WaitsTooLongAfterTheDrop,
        CantAskNext,
        Drops,
        Leaves,
    }

    const STEPS: [Step; 10] = [
        Step::Enters,
        Step::EntersAnotherWindowWithNothing,
        Step::Moves,
        Step::Replies,
        Step::RepliesToAnEarlierDrag,
        Step::AnEarlierDragMovesDropsAndLeaves,
        Step::WaitsTooLongAfterTheDrop,
        Step::CantAskNext,
        Step::Drops,
        Step::Leaves,
    ];

    #[derive(Clone, Default)]
    struct Drag {
        window: u32,
        useful: bool,
        got_data: bool,
        dropped: bool,
        entered: usize,
        submitted: usize,
        finished: Vec<bool>,
    }

    #[derive(Default)]
    struct Desk {
        xdnd: Option<Xdnd>,
        drags: Vec<Drag>,
        asked: Vec<(usize, Request)>,
        cant_ask: bool,
        clock: u32,
    }

    fn data(drag: usize, useful: bool) -> Vec<u8> {
        if useful {
            format!("https://drag.test/{drag}").into_bytes()
        } else {
            Vec::new()
        }
    }

    impl Desk {
        fn now(&self) -> usize {
            self.drags.len() - 1
        }

        fn enter(&mut self, window: u32, useful: bool) {
            self.drags.push(Drag {
                window,
                useful,
                ..Drag::default()
            });
            let source = self.drags.len() as u32;
            let offered = ["text/uri-list", "text/plain"];
            self.xdnd = Some(Xdnd::new(source, window, &offered));
        }

        fn go_on(&mut self, order: &[Step]) {
            let current = self.now();
            let Some(xdnd) = &mut self.xdnd else { return };
            let (asked, cant_ask) = (&mut self.asked, &mut self.cant_ask);
            let settled = xdnd.go_on(|request| {
                let fails = std::mem::take(cant_ask);
                if !fails {
                    asked.push((current, request));
                }
                !fails
            });
            let Some(settled) = settled else { return };
            let drag = &mut self.drags[current];
            if let Some(payload) = settled.entered {
                let text = format!("{payload:?}");
                assert!(text.contains(&format!("drag.test/{current}")), "{order:?}");
                assert_eq!(xdnd.window, drag.window, "{order:?}");
                drag.entered += 1;
            }
            if let Some(accepted) = settled.finished {
                drag.finished.push(accepted);
                drag.submitted += usize::from(accepted);
                self.xdnd = None;
            }
        }

        fn reply(&mut self, at: usize, order: &[Step]) {
            let (drag, request) = self.asked.remove(at);
            let current = self.now();
            let bytes = data(drag, self.drags[drag].useful);
            let Some(xdnd) = &mut self.xdnd else { return };
            let taken = xdnd.takes(request, || Some(bytes));
            assert_eq!(taken, drag == current, "{order:?}: a reply to another drag");
            if taken {
                self.drags[drag].got_data |= self.drags[drag].useful;
                self.go_on(order);
            }
        }

        fn wait_too_long(&mut self, order: &[Step]) -> bool {
            let Some(xdnd) = &mut self.xdnd else {
                return false;
            };
            let Some(wait) = xdnd.dropped_and_waiting() else {
                return false;
            };
            let request = wait.request;
            assert!(xdnd.gives_up(wait), "{order:?}");
            assert!(!xdnd.gives_up(wait), "{order:?}: only once");
            assert!(!xdnd.takes(request, || panic!("a late reply")));
            let current = self.now();
            self.asked
                .retain(|(drag, asked)| (*drag, *asked) != (current, request));
            self.go_on(order);
            true
        }

        fn message(&mut self, drag: usize, step: Step, order: &[Step]) {
            self.clock += 1;
            let (source, window) = (drag as u32 + 1, self.drags[drag].window);
            let Some(xdnd) = Xdnd::of(&mut self.xdnd, source, window) else {
                return;
            };
            assert_eq!(xdnd.source, source, "{order:?}: a message of another drag");
            match step {
                Step::Moves => xdnd.moved(self.clock),
                Step::Drops if xdnd.dropped => return,
                Step::Drops => {
                    xdnd.drop_here(self.clock);
                    self.drags[drag].dropped = true;
                }
                _ => {
                    self.xdnd = None;
                    return;
                }
            }
            self.go_on(order);
        }

        fn take(&mut self, step: Step, order: &[Step]) {
            match step {
                Step::Enters => self.enter(1, true),
                Step::EntersAnotherWindowWithNothing => self.enter(2, false),
                Step::CantAskNext => self.cant_ask = true,
                Step::WaitsTooLongAfterTheDrop => {
                    self.wait_too_long(order);
                }
                Step::Replies => {
                    let current = self.drags.len().wrapping_sub(1);
                    if let Some(at) = self.asked.iter().rposition(|(drag, _)| *drag == current) {
                        self.reply(at, order);
                    }
                }
                Step::RepliesToAnEarlierDrag => {
                    let current = self.drags.len().wrapping_sub(1);
                    if let Some(at) = self.asked.iter().position(|(drag, _)| *drag != current) {
                        self.reply(at, order);
                    }
                }
                Step::AnEarlierDragMovesDropsAndLeaves => {
                    if self.drags.len() > 1 {
                        for step in [Step::Moves, Step::Drops, Step::Leaves] {
                            self.message(self.now() - 1, step, order);
                        }
                    }
                }
                Step::Moves | Step::Drops | Step::Leaves => {
                    if !self.drags.is_empty() {
                        self.message(self.now(), step, order);
                    }
                }
            }
        }
    }

    #[test]
    fn every_order_of_a_drag_submits_a_drop_once_and_never_one_that_ended() {
        const LENGTH: u32 = 6;
        for order in 0..STEPS.len().pow(LENGTH) {
            let mut left = order;
            let order: Vec<Step> = (0..LENGTH)
                .map(|_| {
                    let step = STEPS[left % STEPS.len()];
                    left /= STEPS.len();
                    step
                })
                .collect();
            let mut desk = Desk::default();
            for step in &order {
                desk.take(*step, &order);
            }
            let mut silent = Desk {
                xdnd: desk.xdnd.clone(),
                drags: desk.drags.clone(),
                asked: desk.asked.clone(),
                ..Desk::default()
            };
            while silent.wait_too_long(&order) {}
            assert!(
                silent.xdnd.is_none_or(|xdnd| !xdnd.dropped),
                "{order:?}: a drop ends without any answer"
            );
            let still_open = desk.xdnd.is_some();
            while still_open && !desk.asked.is_empty() {
                desk.reply(0, &order);
            }
            let last = desk.drags.len().wrapping_sub(1);
            for (at, drag) in desk.drags.iter().enumerate() {
                let waited = still_open && at == last;
                assert!(drag.entered <= 1, "{order:?}");
                assert_eq!(drag.submitted, usize::from(drag.finished == [true]));
                assert!(
                    drag.finished.len() <= usize::from(drag.dropped),
                    "{order:?}"
                );
                if waited && drag.dropped {
                    assert_eq!(
                        drag.finished,
                        [drag.got_data],
                        "{order:?}: a drop is answered"
                    );
                }
                if drag.submitted == 1 {
                    assert!(
                        drag.dropped && drag.got_data && drag.entered == 1,
                        "{order:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_program_that_never_answers_one_type_still_drops_the_next() {
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list", "text/x-moz-url", "text/plain"]);
        let note = |asked: &mut Vec<Request>, request| {
            asked.push(request);
            true
        };
        let mut asked = Vec::new();
        assert_eq!(xdnd.go_on(|request| note(&mut asked, request)), None);
        assert_eq!(xdnd.dropped_and_waiting(), None, "a held drag may be slow");
        xdnd.drop_here(7);
        assert!(xdnd.takes(asked[0], || Some(b"# only a note".to_vec())));
        assert_eq!(xdnd.go_on(|request| note(&mut asked, request)), None);
        let wait = xdnd.dropped_and_waiting().unwrap();
        assert_eq!(wait.request, asked[1]);
        assert!(xdnd.gives_up(wait), "it has waited long enough");
        assert_eq!(xdnd.go_on(|request| note(&mut asked, request)), None);
        assert!(!xdnd.takes(asked[1], || panic!("too late")));
        assert!(xdnd.takes(asked[2], || Some(b"text".to_vec())));
        let kinds: Vec<_> = asked.iter().map(|request| request.kind).collect();
        assert_eq!(kinds, ["text/uri-list", "text/x-moz-url", "text/plain"]);
        assert_eq!(xdnd.go_on(|_| false).unwrap().finished, Some(true));
    }

    #[test]
    fn a_wait_ends_only_its_own_drag_when_every_message_has_the_same_time() {
        let dropped = || {
            let mut xdnd = Xdnd::new(9, 1, &["text/uri-list"]);
            xdnd.drop_here(0);
            assert_eq!(xdnd.go_on(|_| true), None);
            xdnd
        };
        let (earlier, mut later) = (dropped(), dropped());
        let (old, own) = (earlier.dropped_and_waiting(), later.dropped_and_waiting());
        let (old, own) = (old.unwrap(), own.unwrap());
        assert_eq!(old.request, own.request, "nothing in X11 tells them apart");
        assert!(!later.gives_up(old));
        assert!(later.gives_up(own));
    }

    #[test]
    fn a_message_counts_only_for_the_drag_of_its_source_and_window() {
        let mut state = Some(Xdnd::new(9, 1, &["text/uri-list"]));
        assert!(Xdnd::of(&mut state, 8, 1).is_none());
        assert!(Xdnd::of(&mut state, 9, 2).is_none());
        assert!(Xdnd::of(&mut state, 9, 1).is_some());
        assert!(Xdnd::of(&mut None, 9, 1).is_none());
    }

    #[test]
    fn a_reply_counts_only_for_its_own_window_type_and_time() {
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list"]);
        xdnd.moved(5);
        let mut asked = None;
        assert_eq!(xdnd.go_on(|request| asked.replace(request).is_none()), None);
        let asked = asked.unwrap();
        for wrong in [
            Request { window: 2, ..asked },
            Request { time: 4, ..asked },
            Request {
                kind: "text/plain",
                ..asked
            },
        ] {
            assert!(!xdnd.takes(wrong, || panic!("read for another drag")));
        }
        assert!(xdnd.takes(asked, || Some(b"https://a.test/".to_vec())));
        assert!(!xdnd.takes(asked, || None), "one reply for one request");
        assert!(xdnd.go_on(|_| false).unwrap().entered.is_some());
        assert!(!xdnd.refuses());
    }

    #[test]
    fn the_view_is_believed_once_it_has_the_data() {
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list"]);
        let mut asked = None;
        assert_eq!(xdnd.go_on(|request| asked.replace(request).is_none()), None);
        xdnd.view_answered(false);
        assert!(!xdnd.refuses(), "nothing has arrived that it could refuse");
        assert!(xdnd.takes(asked.unwrap(), || Some(b"https://a.test/".to_vec())));
        assert!(xdnd.go_on(|_| false).unwrap().entered.is_some());
        for taken in [false, true, false] {
            xdnd.view_answered(taken);
            assert_eq!(xdnd.refuses(), !taken);
        }
    }

    #[test]
    fn a_failed_request_goes_on_with_the_next_type_and_ends_a_waiting_drop() {
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list", "text/plain"]);
        xdnd.drop_here(7);
        let mut kinds = Vec::new();
        let settled = xdnd.go_on(|request| {
            kinds.push(request.kind);
            false
        });
        assert_eq!(kinds, ["text/uri-list", "text/plain"]);
        let nothing = Settled {
            entered: None,
            finished: Some(false),
        };
        assert_eq!(settled, Some(nothing));
        assert!(xdnd.refuses());
    }
}
