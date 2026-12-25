use std::cell::Cell;

thread_local! {
    static LATIN: Cell<bool> = const { Cell::new(true) };
}

pub fn are_latin() -> bool {
    LATIN.get()
}

pub fn set_latin(latin: bool) {
    LATIN.set(latin);
}

pub(super) fn follow(cx: &gpui::App) {
    set_latin(cx.keyboard_layout().types_latin_letters());
}
