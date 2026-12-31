//! Keeps the window active while keyboard focus moves into or out of one of
//! its child windows, such as a native WebView embedded in it.
//!
//! X11 reports such moves as `FocusOut`/`FocusIn` with detail
//! `NotifyInferior`; the keyboard never leaves the window, so treating them
//! as deactivation (as upstream does) blurs the window while the child has
//! focus.

use x11rb::protocol::xproto::{self, ConnectionExt as _, FocusInEvent, NotifyDetail, NotifyMode};
use x11rb::xcb_ffi::XCBConnection;

use crate::linux::XcbAtoms;

pub(crate) fn openbox(xcb: &XCBConnection, root: xproto::Window, atoms: &XcbAtoms) -> bool {
    let manager = |window| {
        xcb.get_property(
            false,
            window,
            atoms._NET_SUPPORTING_WM_CHECK,
            xproto::AtomEnum::WINDOW,
            0,
            1,
        )
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()
    };
    let Some(check) = manager(root).filter(|&id| manager(id) == Some(id)) else {
        return false;
    };
    xcb.get_property(false, check, atoms._NET_WM_NAME, atoms.UTF8_STRING, 0, 64)
        .ok()
        .and_then(|request| request.reply().ok())
        .is_some_and(|reply| reply.value == b"Openbox")
}

pub(crate) fn needs_focus(window: xproto::Window, mapped: bool, focus: &[xproto::Window]) -> bool {
    mapped && !focus.is_empty() && !focus.contains(&window)
}

/// Whether a focus event only moves focus between the window and a child.
pub(crate) fn is_inferior(detail: NotifyDetail) -> bool {
    detail == NotifyDetail::INFERIOR
}

pub(crate) fn is_only_a_grab(event: &FocusInEvent, is_popup: bool) -> bool {
    matches!(event.mode, NotifyMode::GRAB | NotifyMode::UNGRAB)
        && (is_popup || event.detail == NotifyDetail::POINTER)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    type Window = u32;
    const NOBODY: Window = 0;
    const FOLLOWS_POINTER: Window = 1;
    const ROOT: Window = 2;
    const MAIN: Window = 3;
    const PAGE: Window = 4;
    const SECOND: Window = 5;
    const BAR: Window = 6;
    const OTHER_APP: Window = 7;
    const ON_SCREEN: [Window; 6] = [ROOT, MAIN, PAGE, SECOND, BAR, OTHER_APP];

    fn up_from(window: Window) -> Vec<Window> {
        match window {
            NOBODY | FOLLOWS_POINTER => vec![],
            ROOT => vec![ROOT],
            PAGE => vec![PAGE, MAIN, ROOT],
            top_level => vec![top_level, ROOT],
        }
    }

    #[test]
    fn only_a_mapped_window_without_the_keys_accepts_a_focus_offer() {
        for window in [MAIN, SECOND, BAR] {
            for mapped in [false, true] {
                assert!(!needs_focus(window, mapped, &[]));
                for focus in [NOBODY, FOLLOWS_POINTER].into_iter().chain(ON_SCREEN) {
                    let mut path = up_from(focus);
                    if path.is_empty() {
                        path.push(focus);
                    }
                    let owns_keys = focus == window || (window == MAIN && focus == PAGE);
                    assert_eq!(needs_focus(window, mapped, &path), mapped && !owns_keys);
                }
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
    struct Session {
        focus: Window,
        pointer: Window,
        grabbed: bool,
        active: [bool; 3],
        keyboard: Option<Window>,
    }

    impl Session {
        fn gets_keys(&self, window: Window) -> bool {
            let to_pointer = [FOLLOWS_POINTER, ROOT].contains(&self.focus);
            up_from(self.focus).contains(&window)
                || to_pointer && up_from(self.pointer).contains(&window)
        }

        fn hear(&mut self, gains: bool, window: Window, mode: NotifyMode, detail: NotifyDetail) {
            let event = FocusInEvent {
                event: window,
                mode,
                detail,
                ..Default::default()
            };
            let ours = [MAIN, SECOND, BAR].iter().position(|own| *own == window);
            let Some(at) = ours else { return };
            if !is_inferior(detail) && !is_only_a_grab(&event, window == BAR) {
                let from_a_grab = [NotifyMode::GRAB, NotifyMode::UNGRAB].contains(&mode);
                let had_the_keys = window != BAR && up_from(self.focus).contains(&window);
                assert!(
                    !from_a_grab || had_the_keys,
                    "{window} hears a grab: {self:?}"
                );
                self.active[at] = gains;
                self.keyboard = gains.then_some(window);
            }
        }

        fn hovered_below(&self, parent: Window, unless_near: Option<Window>) -> Vec<Window> {
            let under = up_from(self.pointer);
            let near = unless_near.is_some_and(|other| {
                under.contains(&other) || up_from(other).contains(&self.pointer)
            });
            let depth = under.iter().position(|window| *window == parent);
            under[..depth.filter(|_| !near).unwrap_or(0)].to_vec()
        }

        fn server_moves(&mut self, from: Window, to: Window, mode: NotifyMode) {
            use NotifyDetail as Is;
            let (old, new) = (up_from(from), up_from(to));
            let (rises, sinks) = (old.contains(&to), new.contains(&from));
            let (out, through, into) = match (rises, sinks) {
                (true, _) => (Is::ANCESTOR, Is::VIRTUAL, Is::INFERIOR),
                (_, true) => (Is::INFERIOR, Is::VIRTUAL, Is::ANCESTOR),
                _ => (Is::NONLINEAR, Is::NONLINEAR_VIRTUAL, Is::NONLINEAR),
            };
            let left = match from {
                FOLLOWS_POINTER => up_from(self.pointer),
                _ if rises => vec![],
                _ => self.hovered_below(from, sinks.then_some(to)),
            };
            let entered = match to {
                FOLLOWS_POINTER => up_from(self.pointer),
                _ if sinks => vec![],
                _ => self.hovered_below(to, rises.then_some(from)),
            };
            for window in left {
                self.hear(false, window, mode, Is::POINTER);
            }
            for window in old
                .iter()
                .filter(|window| !new.contains(window) || **window == from)
            {
                let detail = if *window == from { out } else { through };
                self.hear(false, *window, mode, detail);
            }
            for window in new
                .iter()
                .rev()
                .filter(|window| !old.contains(window) || **window == to)
            {
                let detail = if *window == to { into } else { through };
                self.hear(true, *window, mode, detail);
            }
            for window in entered.into_iter().rev() {
                self.hear(true, window, mode, Is::POINTER);
            }
        }

        fn focused(mut self, to: Window) -> Self {
            let mode = match self.grabbed {
                true => NotifyMode::WHILE_GRABBED,
                false => NotifyMode::NORMAL,
            };
            if to != self.focus {
                self.server_moves(self.focus, to, mode);
            }
            Session { focus: to, ..self }
        }

        fn grab_toggled(mut self) -> Self {
            match self.grabbed {
                _ if self.focus == ROOT => {}
                false => self.server_moves(self.focus, ROOT, NotifyMode::GRAB),
                true => self.server_moves(ROOT, self.focus, NotifyMode::UNGRAB),
            }
            Session {
                grabbed: !self.grabbed,
                ..self
            }
        }

        fn next(self) -> Vec<Self> {
            let anywhere = [NOBODY, FOLLOWS_POINTER].into_iter().chain(ON_SCREEN);
            let mut next: Vec<_> = anywhere.map(|to| self.focused(to)).collect();
            next.push(self.grab_toggled());
            if ![FOLLOWS_POINTER, ROOT].contains(&self.focus) {
                next.extend(ON_SCREEN.map(|pointer| Session { pointer, ..self }));
            }
            next
        }
    }

    #[test]
    fn a_grab_never_activates_a_window_without_the_keys_and_loses_no_focus_change() {
        let start = Session {
            focus: NOBODY,
            pointer: ROOT,
            grabbed: false,
            active: [false; 3],
            keyboard: None,
        };
        let (mut seen, mut waiting) = (HashSet::from([start]), vec![start]);
        while let Some(session) = waiting.pop() {
            for (at, window) in [MAIN, SECOND, BAR].into_iter().enumerate() {
                let (active, gets_keys) = (session.active[at], session.gets_keys(window));
                assert!(gets_keys || !active, "{window} is active: {session:?}");
                if !session.grabbed && session.focus != ROOT {
                    let keyboard = session.keyboard == Some(window);
                    assert_eq!((active, keyboard), (gets_keys, gets_keys), "{session:?}");
                }
            }
            waiting.extend(session.next().into_iter().filter(|next| seen.insert(*next)));
        }
        assert!(seen.iter().any(|now| now.grabbed && now.active[2]));
    }
}
