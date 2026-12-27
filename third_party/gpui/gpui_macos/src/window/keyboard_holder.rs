use objc2::{MainThreadOnly as _, rc::Retained};
use objc2_app_kit::{NSApplication, NSWindow};

pub(crate) fn a_question_blocks_the_app(window: &NSWindow) -> bool {
    question_over(window).is_some()
}

pub(crate) fn show_in_front_with_keyboard(window: &NSWindow) {
    match question_over(window) {
        Some(question) => {
            if NSApplication::sharedApplication(window.mtm()).isActive() {
                window.orderFront(None);
            } else {
                window.makeKeyAndOrderFront(None);
            }
            question.makeKeyAndOrderFront(None);
        }
        None => window.makeKeyAndOrderFront(None),
    }
}

fn question_over(window: &NSWindow) -> Option<Retained<NSWindow>> {
    NSApplication::sharedApplication(window.mtm())
        .modalWindow()
        .filter(|question| !std::ptr::eq(&**question, window))
}
