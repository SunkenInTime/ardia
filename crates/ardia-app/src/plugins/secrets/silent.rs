use std::thread::ThreadId;

use parking_lot::{Condvar, Mutex};

#[derive(Default)]
struct State {
    asked: usize,
    answer: Option<Result<(), String>>,
}

pub struct SilentStore {
    never_on: ThreadId,
    state: Mutex<State>,
    changed: Condvar,
}

impl SilentStore {
    pub fn never_asked_on_this_thread() -> Self {
        SilentStore {
            never_on: std::thread::current().id(),
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    pub fn ask(&self) -> Result<(), String> {
        assert_ne!(
            std::thread::current().id(),
            self.never_on,
            "the secret store was asked on the thread that must stay free"
        );
        let mut state = self.state.lock();
        state.asked += 1;
        self.changed.notify_all();
        loop {
            if let Some(answer) = &state.answer {
                return answer.clone();
            }
            self.changed.wait(&mut state);
        }
    }

    pub fn wait_until_asked(&self) {
        let mut state = self.state.lock();
        while state.asked == 0 {
            self.changed.wait(&mut state);
        }
    }

    pub fn answer(&self, answer: Result<(), String>) {
        self.state.lock().answer = Some(answer);
        self.changed.notify_all();
    }
}
