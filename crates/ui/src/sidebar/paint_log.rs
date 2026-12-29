use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::{AnyElement, Bounds, IntoElement, Pixels, SharedString, Styled, canvas};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Row,
    NewTabRow,
    ProfileTooltip,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Painted {
    pub mark: Mark,
    pub key: SharedString,
    pub text: SharedString,
    pub icon: bool,
    pub active: bool,
    pub stand_in: bool,
    pub bounds: Bounds<Pixels>,
    pub clip: Bounds<Pixels>,
}

thread_local! {
    static RECORDING: Cell<bool> = const { Cell::new(false) };
    static LOG: RefCell<Vec<Painted>> = const { RefCell::new(Vec::new()) };
}

pub fn recording() -> bool {
    RECORDING.with(Cell::get)
}

pub fn record(on: bool) {
    RECORDING.with(|r| r.set(on));
    LOG.with(|log| log.borrow_mut().clear());
}

pub fn take() -> Vec<Painted> {
    LOG.with(|log| std::mem::take(&mut *log.borrow_mut()))
}

pub fn capture<R>(f: impl FnOnce() -> R) -> (R, Vec<Painted>) {
    if !recording() {
        return (f(), Vec::new());
    }
    struct Guard {
        start: usize,
        active: bool,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            if self.active {
                LOG.with(|log| log.borrow_mut().truncate(self.start));
            }
        }
    }
    let start = LOG.with(|log| log.borrow().len());
    let mut guard = Guard {
        start,
        active: true,
    };
    let result = f();
    guard.active = false;
    let captured = LOG.with(|log| log.borrow_mut().split_off(start));
    (result, captured)
}

pub fn replay_translated(entries: &[Painted], offset: gpui::Point<Pixels>, clip: Bounds<Pixels>) {
    if !recording() || entries.is_empty() {
        return;
    }
    LOG.with(|log| {
        let mut log = log.borrow_mut();
        for entry in entries {
            let mut translated = entry.clone();
            translated.bounds.origin += offset;
            translated.clip.origin += offset;
            translated.clip = translated.clip.intersect(&clip);
            log.push(translated);
        }
    });
}

fn push(painted: Painted) {
    if recording() {
        LOG.with(|log| log.borrow_mut().push(painted));
    }
}

pub struct Probe {
    pub mark: Mark,
    pub key: SharedString,
    pub text: SharedString,
    pub icon: bool,
    pub active: bool,
    pub stand_in: bool,
}

pub fn probe(make: impl FnOnce() -> Probe) -> Option<AnyElement> {
    if !recording() {
        return None;
    }
    let Probe {
        mark,
        key,
        text,
        icon,
        active,
        stand_in,
    } = make();
    let last: Rc<RefCell<Option<Painted>>> = Rc::new(RefCell::new(None));
    let replayed = Rc::clone(&last);
    Some(
        canvas(
            move |_, _, _| {
                crate::window::parts::on_reuse(|| {
                    let replayed = Rc::clone(&replayed);
                    Rc::new(move |_, _| {
                        if let Some(painted) = replayed.borrow().clone() {
                            push(painted);
                        }
                    })
                });
            },
            move |bounds, _, window, _| {
                let painted = Painted {
                    mark,
                    key: key.clone(),
                    text: text.clone(),
                    icon,
                    active,
                    stand_in,
                    bounds,
                    clip: window.content_mask().bounds,
                };
                *last.borrow_mut() = Some(painted.clone());
                push(painted);
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}
