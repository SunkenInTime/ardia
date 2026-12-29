use std::cell::RefCell;
use std::rc::Rc;

pub const UNANSWERED: &str = "webkit_handlers_answered_on_drop";

pub struct Answer<T: 'static> {
    reply: Option<Box<dyn FnOnce(T)>>,
    fallback: Option<T>,
}

impl<T: 'static> Answer<T> {
    pub fn new(fallback: T, reply: impl FnOnce(T) + 'static) -> Self {
        Self {
            reply: Some(Box::new(reply)),
            fallback: Some(fallback),
        }
    }

    pub fn give(mut self, value: T) {
        self.fallback = None;
        if let Some(reply) = self.reply.take() {
            reply(value);
        }
    }

    pub fn shared(self) -> SharedAnswer<T> {
        SharedAnswer(Rc::new(RefCell::new(Some(self))))
    }
}

impl<T: 'static> Drop for Answer<T> {
    fn drop(&mut self) {
        if let (Some(reply), Some(fallback)) = (self.reply.take(), self.fallback.take()) {
            telemetry::counts::count(UNANSWERED);
            reply(fallback);
        }
    }
}

pub struct SharedAnswer<T: 'static>(Rc<RefCell<Option<Answer<T>>>>);

impl<T: 'static> Clone for SharedAnswer<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: 'static> SharedAnswer<T> {
    pub fn give(&self, value: T) {
        let answer = self.0.borrow_mut().take();
        if let Some(answer) = answer {
            answer.give(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn an_answer_dropped_unanswered_replies_with_its_fallback_once() {
        let got = Rc::new(Cell::new(None));
        let seen = Rc::clone(&got);
        drop(Answer::new(7, move |v| seen.set(Some(v))));
        assert_eq!(got.get(), Some(7));
        let got = Rc::new(Cell::new(0));
        let seen = Rc::clone(&got);
        Answer::new(7, move |v| seen.set(seen.get() + v)).give(2);
        assert_eq!(
            got.get(),
            2,
            "a given answer replies once, never with the fallback"
        );
        let got = Rc::new(Cell::new(0));
        let seen = Rc::clone(&got);
        let shared = Answer::new(5, move |v| seen.set(seen.get() + v)).shared();
        let other = shared.clone();
        shared.give(1);
        other.give(1);
        drop(other);
        drop(shared);
        assert_eq!(
            got.get(),
            1,
            "a shared answer replies only to the first give"
        );
    }
}
