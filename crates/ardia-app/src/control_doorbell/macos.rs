use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::Arc;

use ardia_state::WindowId;
use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSString;

use crate::control_doorbell::{PromptResult, Question, shown_window_unavailable};
use crate::coordinator::AppCoordinator;
use crate::host_window::backend::ns_window_of;
use crate::note_center::{Center, Queue, center, observe_on};

const FIRST_BUTTON: isize = 1000;
const ESCAPE: &str = "\u{1b}";

struct ShownSheet {
    alert: Retained<AnyObject>,
    parent: Retained<AnyObject>,
    pending: Option<PendingCount>,
}

struct PendingCount {
    question: Question,
    observer: Option<Retained<AnyObject>>,
}

impl Drop for PendingCount {
    fn drop(&mut self) {
        if let Some(observer) = &self.observer
            && let Some(center) = center(Center::App)
        {
            unsafe {
                let _: () = msg_send![&*center, removeObserver: &**observer];
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SheetState {
    Queued,
    Attached,
    Dismissed,
}

fn take_shown(pending: &mut Option<PendingCount>, state: SheetState) -> Option<PendingCount> {
    match state {
        SheetState::Queued => None,
        SheetState::Attached => pending.take(),
        SheetState::Dismissed => {
            *pending = None;
            None
        }
    }
}

thread_local! {
    static SHOWN: RefCell<HashMap<u64, ShownSheet>> = RefCell::new(HashMap::new());
}

fn visible(window: &AnyObject) -> bool {
    unsafe {
        let shown: bool = msg_send![window, isVisible];
        let minimized: bool = msg_send![window, isMiniaturized];
        shown && !minimized
    }
}

fn sheet_of(alert: &AnyObject) -> *mut AnyObject {
    unsafe { msg_send![alert, window] }
}

fn count_if_attached(ask: u64) {
    let shown = SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        let entry = shown.get_mut(&ask)?;
        let attached: *const AnyObject = unsafe { msg_send![&*entry.parent, attachedSheet] };
        let state = if !attached.is_null() && std::ptr::eq(attached, sheet_of(&entry.alert)) {
            SheetState::Attached
        } else {
            SheetState::Queued
        };
        take_shown(&mut entry.pending, state)
    });
    if let Some(shown) = shown {
        shown.question.count_shown();
    }
}

fn watch_sheet(parent: &AnyObject, question: Question) -> PendingCount {
    let ask = question.ask;
    let carried = question.asked_under.clone();
    let began = RcBlock::new(move |_: NonNull<AnyObject>| {
        let _counting = carried.enter();
        crate::counted::main_queue::soon_on_main(crate::counted::token(), move || {
            count_if_attached(ask);
        });
    });
    let observer = center(Center::App).and_then(|center| {
        observe_on(
            &center,
            "NSWindowWillBeginSheetNotification",
            Some(parent),
            Queue::Posting,
            &began,
        )
    });
    PendingCount { question, observer }
}

pub fn present(
    coordinator: &Arc<AppCoordinator>,
    question: Question,
    window: Option<WindowId>,
    cx: &mut gpui::App,
) {
    let ask = question.ask;
    let policy = coordinator.control_policy();
    let parent = (!shown_window_unavailable(coordinator.config().background, &policy))
        .then_some(window)
        .flatten()
        .and_then(|window| coordinator.gpui_window(&window))
        .and_then(|handle| handle.update(cx, |_, window, _| ns_window_of(window)).ok())
        .flatten()
        .filter(|window| visible(window));
    let Some(parent) = parent else {
        let _counting = question.asked_under.enter();
        coordinator.answer_control_peer(ask, PromptResult::Unshown);
        return;
    };
    let weak = Arc::downgrade(coordinator);
    let count = question.choices().len() as isize;
    let block = RcBlock::new(move |response: isize| {
        SHOWN.with(|shown| shown.borrow_mut().remove(&ask));
        let index = response - FIRST_BUTTON;
        let choice = (0..count).contains(&index).then_some(index as usize);
        if let Some(coordinator) = weak.upgrade() {
            coordinator.answer_control_peer(ask, PromptResult::Chose(choice));
        }
    });
    attach_sheet(question, parent, coordinator.config().background, &block);
}

fn attach_sheet(
    question: Question,
    parent: Retained<AnyObject>,
    hidden: bool,
    completion: &Block<dyn Fn(isize)>,
) {
    let ask = question.ask;
    let alert = unsafe { build(&question) };
    let pending = watch_sheet(&parent, question);
    SHOWN.with(|shown| {
        shown.borrow_mut().insert(
            ask,
            ShownSheet {
                alert: alert.clone(),
                parent: parent.clone(),
                pending: Some(pending),
            },
        )
    });
    unsafe {
        if hidden {
            let _: () = msg_send![&*alert, layout];
            let sheet = sheet_of(&alert);
            let _: () = msg_send![&*parent, beginSheet: sheet, completionHandler: completion];
        } else {
            let _: () = msg_send![
                &*alert,
                beginSheetModalForWindow: &*parent,
                completionHandler: completion
            ];
        }
    }
    count_if_attached(ask);
}

unsafe fn build(question: &Question) -> Retained<AnyObject> {
    unsafe {
        let alert: Retained<AnyObject> = msg_send![class!(NSAlert), new];
        let title = NSString::from_str(crate::control_doorbell::TITLE);
        let message = NSString::from_str(&question.message());
        let _: () = msg_send![&*alert, setMessageText: &*title];
        let _: () = msg_send![&*alert, setInformativeText: &*message];
        let cancel = question.cancel_choice();
        let mut cancel_button: *mut AnyObject = std::ptr::null_mut();
        for (index, title) in question.titles().into_iter().enumerate() {
            let title = NSString::from_str(title);
            let button: *mut AnyObject = msg_send![&*alert, addButtonWithTitle: &*title];
            if index == 0 {
                let none = NSString::from_str("");
                let _: () = msg_send![button, setKeyEquivalent: &*none];
            }
            if index == cancel {
                let escape = NSString::from_str(ESCAPE);
                let _: () = msg_send![button, setKeyEquivalent: &*escape];
                cancel_button = button;
            }
        }
        if !cancel_button.is_null() {
            let window: *mut AnyObject = msg_send![&*alert, window];
            let _: () = msg_send![window, setInitialFirstResponder: cancel_button];
        }
        alert
    }
}

fn dismiss_ask(ask: u64) {
    let shown = SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        let sheet = shown.get_mut(&ask)?;
        take_shown(&mut sheet.pending, SheetState::Dismissed);
        Some((sheet.alert.clone(), sheet.parent.clone()))
    });
    if let Some((alert, parent)) = shown {
        unsafe {
            let sheet = sheet_of(&alert);
            let _: () = msg_send![&*parent, endSheet: sheet, returnCode: 0isize];
        }
    }
}

pub fn dismiss(ask: u64, _: &mut gpui::App) {
    dismiss_ask(ask);
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
