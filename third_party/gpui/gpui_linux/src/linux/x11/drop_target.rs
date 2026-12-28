use gpui::{Pixels, Point};

use crate::linux::external_drop::{DropReader, DroppedPayload};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) window: u32,
    pub(super) kind: &'static str,
    pub(super) time: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Settled {
    pub(super) entered: Option<DroppedPayload>,
    pub(super) finished: Option<bool>,
}

#[derive(Debug)]
pub(crate) struct Xdnd {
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
        Self {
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
        CantAskNext,
        Drops,
        Leaves,
    }

    const STEPS: [Step; 8] = [
        Step::Enters,
        Step::EntersAnotherWindowWithNothing,
        Step::Moves,
        Step::Replies,
        Step::RepliesToAnEarlierDrag,
        Step::CantAskNext,
        Step::Drops,
        Step::Leaves,
    ];

    #[derive(Default)]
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

        fn take(&mut self, step: Step, order: &[Step]) {
            self.clock += 1;
            let time = self.clock;
            match step {
                Step::Enters => self.enter(1, true),
                Step::EntersAnotherWindowWithNothing => self.enter(2, false),
                Step::CantAskNext => self.cant_ask = true,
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
                Step::Moves => {
                    if let Some(xdnd) = &mut self.xdnd {
                        xdnd.moved(time);
                        self.go_on(order);
                    }
                }
                Step::Drops => {
                    if let Some(xdnd) = &mut self.xdnd
                        && !xdnd.dropped
                    {
                        xdnd.drop_here(time);
                        let current = self.now();
                        self.drags[current].dropped = true;
                        self.go_on(order);
                    }
                }
                Step::Leaves => {
                    self.xdnd = None;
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
