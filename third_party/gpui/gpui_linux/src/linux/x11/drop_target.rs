use std::{
    collections::VecDeque,
    sync::atomic::{AtomicU64, Ordering},
};

use gpui::{Pixels, Point};

use crate::linux::external_drop::{DropReader, DroppedPayload};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Request {
    pub(super) window: u32,
    pub(super) kind: &'static str,
    pub(super) time: u32,
    pub(super) property: u32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Answered {
    pub(super) request: Request,
    only_one: bool,
}

const MOST_PROPERTIES: usize = 1024;

#[cfg_attr(test, derive(Clone))]
#[derive(Debug, Default)]
pub(crate) struct Requests {
    free: VecDeque<u32>,
    in_use: VecDeque<u32>,
    unanswered: VecDeque<Request>,
}

impl Requests {
    pub(super) fn next_property(
        &mut self,
        named: impl FnOnce(usize) -> Option<u32>,
    ) -> Option<u32> {
        let property = if let Some(free) = self.free.pop_front() {
            free
        } else if self.in_use.len() < MOST_PROPERTIES {
            named(self.in_use.len())?
        } else {
            let oldest = self.in_use.pop_front()?;
            self.unanswered.retain(|old| old.property != oldest);
            oldest
        };
        self.in_use.push_back(property);
        Some(property)
    }

    pub(super) fn sent(&mut self, request: Request) -> Request {
        self.unanswered.push_back(request);
        request
    }

    pub(super) fn answered(&mut self, answer: Request) -> Option<Answered> {
        let refuses = answer.property == x11rb::NONE;
        let fits = |request: &Request| {
            let property = if refuses {
                request.property
            } else {
                answer.property
            };
            *request == Request { property, ..answer }
        };
        let only_one = self.unanswered.iter().filter(|old| fits(old)).count() == 1;
        let at = self.unanswered.iter().position(fits)?;
        Some(Answered {
            request: self.unanswered.remove(at)?,
            only_one,
        })
    }

    pub(super) fn read(&mut self, answered: Answered, answer: Request, has_data: bool) {
        let Answered { request, only_one } = answered;
        if only_one && (has_data || answer != request) {
            self.in_use.retain(|used| *used != request.property);
            self.free.push_back(request.property);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Wait {
    drag: u64,
    pub(super) request: Request,
    pub(super) last_chance: bool,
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
            last_chance: self.reader.is_the_last_chance(),
        })
    }

    pub(super) fn gives_up(&mut self, wait: Wait) -> bool {
        self.id == wait.drag && self.takes(wait.request, None)
    }

    pub(super) fn takes(&mut self, answered: Request, data: Option<&[u8]>) -> bool {
        if self.asked != Some(answered) {
            return false;
        }
        self.asked = None;
        self.reader.received(data);
        true
    }

    pub(super) fn go_on(
        &mut self,
        mut ask: impl FnMut(u32, &'static str, u32) -> Option<Request>,
    ) -> Option<Settled> {
        while let Some(kind) = self.reader.start_next() {
            self.asked = ask(self.window, kind, self.time);
            if self.asked.is_none() {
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
        Refuses,
        RefusesAnEarlierDrag,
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

    const STEPS_WITHOUT_TIMES: [Step; 8] = [
        Step::Enters,
        Step::Replies,
        Step::RepliesToAnEarlierDrag,
        Step::Refuses,
        Step::RefusesAnEarlierDrag,
        Step::WaitsTooLongAfterTheDrop,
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

    #[derive(Clone, Default)]
    struct Desk {
        xdnd: Option<Xdnd>,
        requests: Requests,
        drags: Vec<Drag>,
        asked: Vec<(usize, Request)>,
        over: Vec<Request>,
        cant_ask: bool,
        has_times: bool,
        clock: u32,
    }

    fn data(drag: usize, useful: bool) -> Vec<u8> {
        if useful {
            format!("https://drag.test/{drag}").into_bytes()
        } else {
            Vec::new()
        }
    }

    fn send(requests: &mut Requests, window: u32, kind: &'static str, time: u32) -> Request {
        let property = requests.next_property(|at| Some(100 + at as u32)).unwrap();
        requests.sent(Request {
            window,
            kind,
            time,
            property,
        })
    }

    fn finish(requests: &mut Requests, answer: Request) -> Option<Request> {
        let answered = requests.answered(answer)?;
        requests.read(answered, answer, true);
        Some(answered.request)
    }

    fn refusal(request: Request) -> Request {
        Request {
            property: 0,
            ..request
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
            let (requests, over) = (&mut self.requests, &mut self.over);
            let settled = xdnd.go_on(|window, kind, time| {
                if std::mem::take(cant_ask) {
                    return None;
                }
                let request = send(requests, window, kind, time);
                asked.push((current, request));
                over.retain(|old| *old != request);
                Some(request)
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
            let answered = finish(&mut self.requests, request);
            assert!(answered.is_none_or(|found| found == request), "{order:?}");
            let bytes = data(drag, self.drags[drag].useful);
            let Some(xdnd) = &mut self.xdnd else { return };
            let taken = answered.is_some_and(|found| xdnd.takes(found, Some(&bytes)));
            let waits = drag == current && !self.over.contains(&request);
            assert_eq!(taken, waits, "{order:?}: a reply to another request");
            if taken {
                self.drags[drag].got_data |= self.drags[drag].useful;
                self.go_on(order);
            }
        }

        fn refuse(&mut self, at: usize, order: &[Step]) {
            let (drag, request) = self.asked.remove(at);
            let current = self.now();
            let found = finish(&mut self.requests, refusal(request));
            self.over.push(request);
            let Some((xdnd, found)) = self.xdnd.as_mut().zip(found) else {
                return;
            };
            if xdnd.takes(found, None) {
                let own = drag == current || self.over.contains(&found);
                assert!(own, "{order:?}: an earlier drag refused, not this one");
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
            assert!(xdnd.gives_up(wait), "{order:?}");
            assert!(!xdnd.gives_up(wait), "{order:?}: only once");
            self.over.push(wait.request);
            self.go_on(order);
            true
        }

        fn message(&mut self, drag: usize, step: Step, order: &[Step]) {
            self.clock += u32::from(self.has_times);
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
            let current = self.drags.len().wrapping_sub(1);
            let own = self.asked.iter().rposition(|(drag, _)| *drag == current);
            let earlier = self.asked.iter().position(|(drag, _)| *drag != current);
            match step {
                Step::Enters => self.enter(1, true),
                Step::EntersAnotherWindowWithNothing => self.enter(2, false),
                Step::CantAskNext => self.cant_ask = true,
                Step::WaitsTooLongAfterTheDrop => {
                    self.wait_too_long(order);
                }
                Step::Replies => {
                    if let Some(at) = own {
                        self.reply(at, order);
                    }
                }
                Step::RepliesToAnEarlierDrag => {
                    if let Some(at) = earlier {
                        self.reply(at, order);
                    }
                }
                Step::Refuses => {
                    if let Some(at) = own {
                        self.refuse(at, order);
                    }
                }
                Step::RefusesAnEarlierDrag => {
                    if let Some(at) = earlier {
                        self.refuse(at, order);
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

    fn try_every_order(steps: &[Step], has_times: bool) {
        const LENGTH: u32 = 6;
        for order in 0..steps.len().pow(LENGTH) {
            let mut left = order;
            let order: Vec<Step> = (0..LENGTH)
                .map(|_| {
                    let step = steps[left % steps.len()];
                    left /= steps.len();
                    step
                })
                .collect();
            let mut desk = Desk {
                has_times,
                ..Desk::default()
            };
            for step in &order {
                desk.take(*step, &order);
            }
            let mut silent = desk.clone();
            while silent.wait_too_long(&order) {}
            assert!(
                silent.xdnd.is_none_or(|xdnd| !xdnd.dropped),
                "{order:?}: a drop ends without any answer"
            );
            let still_open = desk.xdnd.is_some();
            while still_open && !desk.asked.is_empty() {
                desk.reply(0, &order);
            }
            while desk.wait_too_long(&order) {}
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
    fn every_order_of_a_drag_submits_a_drop_once_and_never_one_that_ended() {
        try_every_order(&STEPS, true);
    }

    #[test]
    fn no_order_mixes_up_drags_whose_messages_all_have_the_time_0() {
        try_every_order(&STEPS_WITHOUT_TIMES, false);
    }

    fn waiting(xdnd: &mut Xdnd, requests: &mut Requests) -> Request {
        let settled = xdnd.go_on(|window, kind, time| Some(send(requests, window, kind, time)));
        assert_eq!(settled, None);
        xdnd.asked.unwrap()
    }

    #[test]
    fn a_program_that_never_answers_one_type_still_drops_the_next() {
        let requests = &mut Requests::default();
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list", "text/x-moz-url", "text/plain"]);
        let links = waiting(&mut xdnd, requests);
        assert_eq!(xdnd.dropped_and_waiting(), None, "a held drag may be slow");
        xdnd.drop_here(7);
        assert!(xdnd.takes(links, Some(b"# only a note")));
        let titled = waiting(&mut xdnd, requests);
        let wait = xdnd.dropped_and_waiting().unwrap();
        assert_eq!((wait.request, wait.last_chance), (titled, false));
        assert!(xdnd.gives_up(wait), "it has waited long enough");
        let text = waiting(&mut xdnd, requests);
        assert!(!xdnd.takes(titled, Some(b"too late")));
        let wait = xdnd.dropped_and_waiting().unwrap();
        assert!(wait.last_chance, "nothing else can save this drop");
        assert!(xdnd.takes(text, Some(b"text")));
        let kinds = [links, titled, text].map(|request| request.kind);
        assert_eq!(kinds, ["text/uri-list", "text/x-moz-url", "text/plain"]);
        assert_eq!(xdnd.go_on(|_, _, _| None).unwrap().finished, Some(true));
    }

    #[test]
    fn a_link_that_is_here_never_waits_long_for_its_text() {
        let requests = &mut Requests::default();
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list", "text/plain"]);
        xdnd.drop_here(7);
        let links = waiting(&mut xdnd, requests);
        assert!(!xdnd.dropped_and_waiting().unwrap().last_chance);
        assert!(xdnd.takes(links, Some(b"https://a.test/")));
        waiting(&mut xdnd, requests);
        assert!(!xdnd.dropped_and_waiting().unwrap().last_chance);
    }

    #[test]
    fn an_answer_to_an_earlier_drag_never_counts_for_a_later_one_with_the_same_time() {
        let requests = &mut Requests::default();
        let mut dropped = || {
            let mut xdnd = Xdnd::new(9, 1, &["text/uri-list"]);
            xdnd.drop_here(0);
            let request = waiting(&mut xdnd, requests);
            (xdnd, request)
        };
        let ((earlier, old), (mut later, own)) = (dropped(), dropped());
        assert_eq!(refusal(old), refusal(own), "only the property differs");
        assert!(!later.gives_up(earlier.dropped_and_waiting().unwrap()));
        let mut late_data = requests.clone();
        assert_eq!(finish(&mut late_data, old), Some(old));
        assert!(!later.takes(old, Some(b"https://earlier.test/")));
        assert_eq!(finish(requests, refusal(old)), Some(old));
        assert!(!later.takes(old, None));
        assert_eq!(finish(requests, refusal(own)), Some(own));
        assert!(later.takes(own, None));
        assert_eq!(finish(requests, refusal(own)), None, "one answer each");
    }

    #[test]
    fn a_property_is_used_again_only_once_its_answer_has_come() {
        let mut requests = Requests::default();
        for _ in 0..100 {
            let request = send(&mut requests, 1, "text/uri-list", 0);
            assert_eq!(request.property, 100, "one drag at a time needs one name");
            assert_eq!(finish(&mut requests, request), Some(request));
            let refused = send(&mut requests, 1, "text/uri-list", 0);
            assert_eq!(finish(&mut requests, refusal(refused)), Some(refused));
        }
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list"]);
        let old = waiting(&mut xdnd, &mut requests);
        for _ in 0..200 {
            let mut later = Xdnd::new(9, 1, &["text/uri-list"]);
            let own = waiting(&mut later, &mut requests);
            assert_ne!(own.property, old.property);
            assert!(!later.takes(old, Some(b"https://old.test/")));
            assert_eq!(finish(&mut requests, own), Some(own));
        }
        assert_eq!(
            finish(&mut requests, old),
            Some(old),
            "its own drag knows it"
        );
    }

    #[test]
    fn two_open_requests_never_share_a_name_whichever_is_answered_first() {
        for answered_first in 0..3 {
            let mut requests = Requests::default();
            let mut open: Vec<_> = (0..3)
                .map(|_| send(&mut requests, 1, "text/uri-list", 0))
                .collect();
            let done = open.remove(answered_first);
            assert_eq!(finish(&mut requests, done), Some(done));
            open.extend((0..3).map(|_| send(&mut requests, 1, "text/uri-list", 0)));
            let mut names: Vec<_> = open.iter().map(|request| request.property).collect();
            names.sort();
            assert_eq!(names, [100, 101, 102, 103, 104], "one is used again");
        }
    }

    #[test]
    fn a_refusal_that_could_be_for_two_requests_frees_no_property() {
        let mut requests = Requests::default();
        let first = send(&mut requests, 1, "text/uri-list", 0);
        let second = send(&mut requests, 1, "text/uri-list", 0);
        assert_eq!(finish(&mut requests, refusal(second)), Some(first));
        let third = send(&mut requests, 1, "text/uri-list", 0);
        assert!(third.property != first.property && third.property != second.property);
        assert_eq!(finish(&mut requests, first), None, "late, and for nobody");
        assert_eq!(finish(&mut requests, third), Some(third));
    }

    #[test]
    fn a_name_whose_data_was_not_read_is_never_offered_to_the_next_drag() {
        let mut requests = Requests::default();
        let in_pieces = send(&mut requests, 1, "text/uri-list", 0);
        let answered = requests.answered(in_pieces).unwrap();
        requests.read(answered, in_pieces, false);
        let next = send(&mut requests, 1, "text/uri-list", 0);
        assert_ne!(next.property, in_pieces.property);
        assert_eq!(finish(&mut requests, in_pieces), None);
    }

    #[test]
    fn a_second_answer_to_one_request_is_not_a_refusal_of_the_next() {
        let mut requests = Requests::default();
        let first = send(&mut requests, 1, "text/uri-list", 0);
        let second = send(&mut requests, 1, "text/uri-list", 0);
        assert_eq!(finish(&mut requests, first), Some(first));
        assert_eq!(finish(&mut requests, first), None, "its name is free now");
        assert_eq!(finish(&mut requests, second), Some(second));
    }

    #[test]
    fn a_program_that_never_answers_takes_no_more_than_1024_names() {
        let mut requests = Requests::default();
        let mut named = 0;
        for turn in 0..3 * MOST_PROPERTIES {
            let property = requests.next_property(|at| {
                named += 1;
                Some(100 + at as u32)
            });
            let property = property.expect("the next drop still works");
            assert!(requests.unanswered.iter().all(|r| r.property != property));
            let request = requests.sent(Request {
                window: 1,
                kind: "text/uri-list",
                time: 0,
                property,
            });
            assert_eq!(requests.unanswered.len(), MOST_PROPERTIES.min(turn + 1));
            assert_eq!(finish(&mut requests.clone(), request), Some(request));
        }
        assert_eq!(named, MOST_PROPERTIES);
        let mut nameless = Requests::default();
        assert_eq!(nameless.next_property(|_| None), None);
        assert_eq!(nameless.next_property(|at| Some(at as u32)), Some(0));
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
    fn a_reply_counts_only_for_its_own_window_type_time_and_property() {
        let requests = &mut Requests::default();
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list"]);
        xdnd.moved(5);
        let asked = waiting(&mut xdnd, requests);
        requests.next_property(|at| Some(100 + at as u32));
        for wrong in [
            Request { window: 2, ..asked },
            Request { time: 4, ..asked },
            Request {
                kind: "text/plain",
                ..asked
            },
            Request {
                property: asked.property + 1,
                ..asked
            },
            Request {
                property: 7,
                ..asked
            },
        ] {
            assert_eq!(finish(requests, wrong), None);
            assert!(!xdnd.takes(wrong, Some(b"for another drag")));
        }
        assert_eq!(finish(requests, asked), Some(asked));
        assert!(xdnd.takes(asked, Some(b"https://a.test/")));
        assert!(!xdnd.takes(asked, None), "one reply for one request");
        assert!(xdnd.go_on(|_, _, _| None).unwrap().entered.is_some());
        assert!(!xdnd.refuses());
    }

    #[test]
    fn the_view_is_believed_once_it_has_the_data() {
        let mut xdnd = Xdnd::new(9, 1, &["text/uri-list"]);
        let asked = waiting(&mut xdnd, &mut Requests::default());
        xdnd.view_answered(false);
        assert!(!xdnd.refuses(), "nothing has arrived that it could refuse");
        assert!(xdnd.takes(asked, Some(b"https://a.test/")));
        assert!(xdnd.go_on(|_, _, _| None).unwrap().entered.is_some());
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
        let settled = xdnd.go_on(|_, kind, _| {
            kinds.push(kind);
            None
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
