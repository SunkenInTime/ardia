use std::{cell::Cell, rc::Rc};

use gpui_util::ResultExt as _;
use x11rb::{
    CURRENT_TIME,
    connection::Connection as _,
    protocol::xproto::{self, ConnectionExt as _, GetInputFocusReply as Focus},
    wrapper::ConnectionExt as _,
    xcb_ffi::XCBConnection,
};

use crate::linux::{KEYS_FOLLOW_POINTER, X11NativeViews, XcbAtoms};

pub(crate) struct PopupKeyboard {
    xcb: Rc<XCBConnection>,
    root: xproto::Window,
    popup: xproto::Window,
    atoms: XcbAtoms,
    lender: Cell<Option<Focus>>,
    pub(crate) focused_at: Cell<xproto::Timestamp>,
}

impl PopupKeyboard {
    pub(crate) fn new(
        xcb: Rc<XCBConnection>,
        root: xproto::Window,
        popup: xproto::Window,
        atoms: XcbAtoms,
    ) -> Rc<Self> {
        Rc::new(Self {
            xcb,
            root,
            popup,
            atoms,
            lender: Cell::default(),
            focused_at: Cell::new(CURRENT_TIME),
        })
    }

    fn held(&self) -> Option<Focus> {
        self.xcb.get_input_focus().ok()?.reply().log_err()
    }

    fn give(&self, to: Focus, time: xproto::Timestamp) -> anyhow::Result<()> {
        self.xcb
            .set_input_focus(to.revert_to, to.focus, time)?
            .check()?;
        let (append, text) = (xproto::PropMode::APPEND, xproto::AtomEnum::STRING);
        self.xcb
            .change_property8(append, self.root, self.atoms._ARDIA_FOCUS_MOVED, text, &[])?;
        Ok(self.xcb.flush()?)
    }

    pub(crate) fn take(&self) {
        let Some(held) = self.held().filter(|held| held.focus != self.popup) else {
            return;
        };
        let popup = Focus {
            focus: self.popup,
            revert_to: xproto::InputFocus::PARENT,
            ..held
        };
        self.focused_at.set(CURRENT_TIME);
        if self.give(popup, CURRENT_TIME).log_err().is_some() {
            self.lender.set(Some(held));
        }
    }

    pub(crate) fn let_go(&self, manager_decides: bool) {
        let holds = self.held().is_some_and(|held| held.focus == self.popup);
        let Some(lender) = self.lender.take().filter(|_| holds) else {
            return;
        };
        let nobody = Focus {
            focus: KEYS_FOLLOW_POINTER,
            ..lender
        };
        let time = self.focused_at.get();
        if manager_decides || self.give(lender, time).is_err() {
            self.give(nobody, time).log_err();
        }
    }

    pub(crate) fn pressed_somewhere(&self, views: &X11NativeViews) {
        let pointer = self.xcb.query_pointer(self.root).ok();
        let pointer = pointer.and_then(|cookie| cookie.reply().log_err());
        let pressed_after_focus = self.focused_at.get() != CURRENT_TIME;
        let lender = self.lender.get().filter(|_| pressed_after_focus);
        let (Some(lender), Some(pointer)) = (lender, pointer) else {
            return;
        };
        if self.is_popup_or_menu(pointer.child) != Some(true) {
            let on_lender = self.top_level(lender.focus) == Some(pointer.child);
            self.let_go(!on_lender && views.window_manager_runs());
        }
    }

    fn is_popup_or_menu(&self, window: xproto::Window) -> Option<bool> {
        let (key, kind) = (self.atoms._NET_WM_WINDOW_TYPE, xproto::AtomEnum::ATOM);
        let kind = self.xcb.get_property(false, window, key, kind, 0, 1).ok()?;
        let attributes = self.xcb.get_window_attributes(window).ok()?;
        Some(attributes.reply().ok()?.override_redirect && kind.reply().ok()?.value_len > 0)
    }

    fn top_level(&self, window: xproto::Window) -> Option<xproto::Window> {
        let parent = self.xcb.query_tree(window).ok()?.reply().ok()?.parent;
        if parent == self.root {
            return Some(window);
        }
        self.top_level(parent)
    }
}
