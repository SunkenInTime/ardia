use x11rb::{
    connection::Connection,
    errors::{ConnectionError, ReplyError},
    protocol::xproto::{
        self, AtomEnum, ConfigWindow, ConfigureRequestEvent, ConfigureWindowAux,
        ConnectionExt as _, EventMask, PropMode, StackMode, Window,
    },
    wrapper::ConnectionExt as _,
};

const NOT_OPENED_BY_THE_USER: u32 = 0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FrontWindow(Option<Window>);

impl FrontWindow {
    pub(crate) fn came_forward(&mut self, window: Window) {
        self.0 = Some(window);
    }

    pub(crate) fn opening(
        &mut self,
        window: Window,
        opening: Opening,
        is_shown: impl Fn(Window) -> bool,
    ) -> Option<UnfocusedOpen> {
        if opening.popup {
            return None;
        }
        if opening.focus {
            if !opening.floating {
                self.came_forward(window);
            }
            return None;
        }
        Some(UnfocusedOpen {
            below: self.0.filter(|&front| !opening.floating && is_shown(front)),
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Opening {
    pub(crate) focus: bool,
    pub(crate) popup: bool,
    pub(crate) floating: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnfocusedOpen {
    below: Option<Window>,
}

impl UnfocusedOpen {
    pub(crate) fn before_map(
        self,
        xcb: &impl Connection,
        window: Window,
        user_time: xproto::Atom,
    ) -> Result<(), ReplyError> {
        if let Some(sibling) = self.below {
            xcb.configure_window(
                window,
                &ConfigureWindowAux::new()
                    .sibling(sibling)
                    .stack_mode(StackMode::BELOW),
            )?
            .ignore_error();
        }
        xcb.change_property32(
            PropMode::REPLACE,
            window,
            user_time,
            AtomEnum::CARDINAL,
            &[NOT_OPENED_BY_THE_USER],
        )?
        .check()
    }

    pub(crate) fn after_map(
        self,
        xcb: &impl Connection,
        window: Window,
        root: Window,
        is_shown: impl Fn(Window) -> bool,
    ) -> Result<(), ConnectionError> {
        let Some(sibling) = self.below.filter(|&front| is_shown(front)) else {
            return Ok(());
        };
        xcb.send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            restack_below(window, sibling, root),
        )?
        .ignore_error();
        Ok(())
    }
}

fn restack_below(window: Window, sibling: Window, root: Window) -> ConfigureRequestEvent {
    ConfigureRequestEvent {
        response_type: xproto::CONFIGURE_REQUEST_EVENT,
        stack_mode: StackMode::BELOW,
        sequence: 0,
        parent: root,
        window,
        sibling,
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        border_width: 0,
        value_mask: ConfigWindow::SIBLING | ConfigWindow::STACK_MODE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BROWSER: Opening = Opening {
        focus: true,
        popup: false,
        floating: false,
    };
    const UNFOCUSED: Opening = Opening {
        focus: false,
        ..BROWSER
    };

    fn shown(_: Window) -> bool {
        true
    }

    fn below(sibling: Option<Window>) -> Option<UnfocusedOpen> {
        Some(UnfocusedOpen { below: sibling })
    }

    #[test]
    fn windows_restored_without_focus_open_below_the_one_that_asked_for_it() {
        let mut front = FrontWindow::default();
        assert_eq!(front.opening(1, BROWSER, shown), None);
        assert_eq!(front.opening(2, UNFOCUSED, shown), below(Some(1)));
        assert_eq!(front.opening(3, UNFOCUSED, shown), below(Some(1)));
    }

    #[test]
    fn an_unfocused_window_opens_below_the_window_used_last() {
        let mut front = FrontWindow::default();
        front.opening(1, BROWSER, shown);
        front.opening(2, BROWSER, shown);
        assert_eq!(front.opening(3, UNFOCUSED, shown), below(Some(2)));
        front.came_forward(1);
        assert_eq!(front.opening(4, UNFOCUSED, shown), below(Some(1)));
    }

    #[test]
    fn an_unfocused_window_has_nothing_to_open_below_while_the_front_one_is_not_shown() {
        let mut front = FrontWindow::default();
        assert_eq!(front.opening(1, UNFOCUSED, shown), below(None));
        front.opening(2, BROWSER, shown);
        assert_eq!(front.opening(3, UNFOCUSED, |w| w != 2), below(None));
        assert_eq!(front.opening(4, UNFOCUSED, |w| w == 2), below(Some(2)));
    }

    #[test]
    fn floating_windows_and_popups_never_go_below_a_browser_window_or_replace_it() {
        let mut front = FrontWindow::default();
        front.opening(1, BROWSER, shown);
        for focus in [true, false] {
            let popup = Opening {
                focus,
                popup: true,
                floating: false,
            };
            assert_eq!(front.opening(2, popup, shown), None);
        }
        let floating = Opening {
            floating: true,
            ..BROWSER
        };
        assert_eq!(front.opening(3, floating, shown), None);
        let unfocused = Opening {
            floating: true,
            ..UNFOCUSED
        };
        assert_eq!(front.opening(4, unfocused, shown), below(None));
        assert_eq!(front.opening(5, UNFOCUSED, shown), below(Some(1)));
    }
}
