use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, PostMessageW, SetTimer};

use super::window;

type Finished = Box<dyn FnOnce(Box<dyn Any + Send>)>;

type Done = (u64, Box<dyn Any + Send>);

thread_local! {
    static DONE: (Sender<Done>, Receiver<Done>) = channel();
    static WAITING: RefCell<HashMap<u64, Finished>> = RefCell::default();
    static TIMED: RefCell<HashMap<u64, Box<dyn FnOnce()>>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(1) };
    static PORT: Cell<isize> = const { Cell::new(0) };
}

fn port() -> Option<isize> {
    if PORT.get() == 0 {
        PORT.set(window::create()?.0 as isize);
    }
    Some(PORT.get())
}

pub(crate) fn off_the_main_thread<T: Send + 'static>(
    name: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(Option<T>) + 'static,
) {
    let Some(port) = port() else {
        return done(None);
    };
    let id = NEXT.get();
    NEXT.set(id + 1);
    let slot = std::rc::Rc::new(RefCell::new(Some(done)));
    let answer = slot.clone();
    WAITING.with_borrow_mut(|waiting| {
        waiting.insert(
            id,
            Box::new(move |value: Box<dyn Any + Send>| {
                if let Some(done) = answer.borrow_mut().take() {
                    done(value.downcast::<T>().ok().map(|value| *value));
                }
            }),
        )
    });
    let finished = DONE.with(|(sender, _)| sender.clone());
    let started = crate::counted::thread_under(name, crate::counted::token(), move || {
        let value: Box<dyn Any + Send> = Box::new(work());
        if finished.send((id, value)).is_err() {
            return;
        }
        let _ = unsafe {
            PostMessageW(
                Some(HWND(port as *mut _)),
                window::JOB_DONE,
                WPARAM(0),
                LPARAM(0),
            )
        };
    });
    if started.is_err() {
        WAITING.with_borrow_mut(|waiting| waiting.remove(&id));
        if let Some(done) = slot.borrow_mut().take() {
            done(None);
        }
    }
}

pub(crate) fn after(milliseconds: u32, then: impl FnOnce() + 'static) {
    let Some(port) = port() else {
        return then();
    };
    let id = NEXT.get();
    NEXT.set(id + 1);
    TIMED.with_borrow_mut(|timed| timed.insert(id, Box::new(then)));
    let set = unsafe {
        SetTimer(
            Some(HWND(port as *mut _)),
            window::FIRST_TIMER + id as usize,
            milliseconds,
            None,
        )
    };
    if set == 0 {
        rang(window::FIRST_TIMER + id as usize);
    }
}

pub(super) fn run_all_now() {
    let timed: Vec<Box<dyn FnOnce()>> =
        TIMED.with_borrow_mut(|timed| timed.drain().map(|(_, then)| then).collect());
    for then in timed {
        then();
    }
}

pub(super) fn rang(timer: usize) {
    let id = (timer - window::FIRST_TIMER) as u64;
    if let Some(port) = port() {
        let _ = unsafe { KillTimer(Some(HWND(port as *mut _)), timer) };
    }
    let then = TIMED.with_borrow_mut(|timed| timed.remove(&id));
    if let Some(then) = then {
        then();
    }
}

pub(super) fn settle() {
    let finished: Vec<Done> = DONE.with(|(_, receiver)| receiver.try_iter().collect());
    for (id, value) in finished {
        let waiting = WAITING.with_borrow_mut(|waiting| waiting.remove(&id));
        if let Some(done) = waiting {
            done(value);
        }
    }
}
