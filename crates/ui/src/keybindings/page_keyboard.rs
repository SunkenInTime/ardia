use std::cell::Cell;

use gpui::{AnyWindowHandle, App, WindowId};

use super::plugins::cancel_pending;

type PageKeyboardOwner = fn() -> Option<WindowId>;
type PageKeyboardTaker = fn(AnyWindowHandle);

thread_local! {
    static PAGE_KEYBOARD_OWNER: Cell<PageKeyboardOwner> = const { Cell::new(|| None) };
    static PAGE_KEYBOARD_TAKER: Cell<PageKeyboardTaker> = const { Cell::new(|_| {}) };
    static PAGE_LOST_KEYBOARD: Cell<bool> = const { Cell::new(false) };
}

pub fn set_page_keyboard_owner(owner: PageKeyboardOwner) {
    PAGE_KEYBOARD_OWNER.set(owner);
}

pub fn set_page_keyboard_taker(taker: PageKeyboardTaker) {
    PAGE_KEYBOARD_TAKER.set(taker);
}

pub fn take_from_page(window: AnyWindowHandle) {
    PAGE_KEYBOARD_TAKER.get()(window);
}

pub fn page_lost_keyboard() {
    PAGE_LOST_KEYBOARD.set(true);
}

pub(super) fn end_chord_of_left_page(cx: &mut App) {
    if PAGE_LOST_KEYBOARD.take() {
        cancel_pending(None, cx);
    }
}

pub(super) fn keyboard_window(cx: &mut App) -> Option<WindowId> {
    end_chord_of_left_page(cx);
    window_with_keyboard(cx)
}

pub fn window_with_keyboard(cx: &App) -> Option<WindowId> {
    cx.active_window()
        .map(|handle| handle.window_id())
        .or_else(PAGE_KEYBOARD_OWNER.get())
}
