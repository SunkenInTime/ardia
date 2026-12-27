use objc2::{MainThreadOnly as _, rc::Retained};
use objc2_app_kit::{NSApplication, NSWindow};

pub(crate) fn a_question_blocks_the_app(window: &NSWindow) -> bool {
    question_over(window).is_some()
}

pub(crate) fn show_in_front_with_keyboard(window: &NSWindow) {
    let question = question_over(window);
    window.makeKeyAndOrderFront(None);
    if let Some(question) = question {
        question.makeKeyAndOrderFront(None);
    }
}

pub(crate) fn give_keyboard(window: &NSWindow) {
    match question_over(window) {
        Some(question) => question.makeKeyWindow(),
        None => window.makeKeyWindow(),
    }
}

fn question_over(window: &NSWindow) -> Option<Retained<NSWindow>> {
    NSApplication::sharedApplication(window.mtm())
        .modalWindow()
        .filter(|question| !std::ptr::eq(&**question, window))
}
