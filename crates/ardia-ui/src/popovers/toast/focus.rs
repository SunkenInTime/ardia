use ardia_state::windows::MAX_TOASTS;
use ardia_state::{BrowserState, WindowId};
use gpui::{App, Context, FocusHandle, KeyDownEvent, Subscription, Window};

use super::{HoldBy, ToastHold, has_two_buttons, shown_toasts};
use crate::msg::Msg;

pub fn plain_tab(event: &KeyDownEvent) -> Option<bool> {
    let modifiers = event.keystroke.modifiers;
    let plain = event.keystroke.key == "tab"
        && !modifiers.control
        && !modifiers.alt
        && !modifiers.platform
        && !modifiers.function;
    plain.then_some(modifiers.shift)
}

fn two_button_toasts(state: &BrowserState, window_id: &WindowId) -> Vec<u64> {
    state
        .window(window_id.as_str())
        .into_iter()
        .flat_map(|browser| shown_toasts(state, browser))
        .filter(|toast| has_two_buttons(toast))
        .map(|toast| toast.id)
        .collect()
}

#[derive(Clone)]
pub struct ToastFocus {
    slots: [(Option<u64>, [FocusHandle; 2]); MAX_TOASTS],
}

impl ToastFocus {
    pub fn new(cx: &App) -> Self {
        Self {
            slots: std::array::from_fn(|_| {
                (None, [(); 2].map(|()| cx.focus_handle().tab_stop(true)))
            }),
        }
    }

    pub fn watch<V: 'static>(
        &self,
        window: &mut Window,
        cx: &mut Context<V>,
        changed: fn(&mut V, &mut Window, &mut Context<V>),
    ) -> Vec<Subscription> {
        self.slots
            .iter()
            .flat_map(|(_, chips)| chips)
            .flat_map(|chip| {
                [
                    cx.on_focus_in(chip, window, changed),
                    cx.on_blur(chip, window, changed),
                ]
            })
            .collect()
    }

    pub fn sync(
        &mut self,
        state: &BrowserState,
        window_id: &WindowId,
        root: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        let two_buttons = two_button_toasts(state, window_id);
        self.assign(&two_buttons);
        if let Some((None, chip)) = self.focused(window) {
            let next = two_buttons
                .last()
                .and_then(|id| self.chips(*id))
                .map_or(root, |chips| &chips[chip]);
            window.focus(next, cx);
        }
    }

    pub fn hold_change(&self, hold: &ToastHold, window: &Window) -> Option<Msg> {
        let on = self.focused(window).and_then(|(id, _)| id);
        if on == hold.focused {
            return None;
        }
        Some(Msg::ToastHeld {
            id: on.or(hold.focused)?,
            by: HoldBy::Focus,
            held: on.is_some(),
        })
    }

    pub fn step(
        &self,
        back: bool,
        state: &BrowserState,
        window_id: &WindowId,
        root: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let on_root = window.focused(cx).is_none_or(|focused| focused == *root);
        if !on_root && self.focused(window).is_none() {
            return false;
        }
        let two_buttons = two_button_toasts(state, window_id);
        if two_buttons.is_empty() {
            return false;
        }
        cx.stop_propagation();
        if let Some(target) = self.after_tab(&two_buttons, back, window) {
            window.focus(target, cx);
        }
        true
    }

    pub fn leave(&self, root: &FocusHandle, window: &mut Window, cx: &mut App) -> bool {
        let focused = self.focused(window).is_some();
        if focused {
            window.focus(root, cx);
        }
        focused
    }

    pub fn chips(&self, id: u64) -> Option<&[FocusHandle; 2]> {
        self.slots
            .iter()
            .find(|(toast, _)| *toast == Some(id))
            .map(|(_, chips)| chips)
    }

    pub fn focused(&self, window: &Window) -> Option<(Option<u64>, usize)> {
        self.slots.iter().find_map(|(toast, chips)| {
            let chip = chips.iter().position(|chip| chip.is_focused(window))?;
            Some((*toast, chip))
        })
    }

    fn assign(&mut self, two_buttons: &[u64]) {
        for (toast, _) in &mut self.slots {
            toast.take_if(|id| !two_buttons.contains(id));
        }
        for id in two_buttons {
            if self.chips(*id).is_none()
                && let Some((toast, _)) = self.slots.iter_mut().find(|(toast, _)| toast.is_none())
            {
                *toast = Some(*id);
            }
        }
    }

    fn after_tab(&self, two_buttons: &[u64], back: bool, window: &Window) -> Option<&FocusHandle> {
        let stops: Vec<&FocusHandle> = two_buttons
            .iter()
            .rev()
            .filter_map(|id| self.chips(*id))
            .flatten()
            .collect();
        let count = stops.len();
        let target = match (stops.iter().position(|stop| stop.is_focused(window)), back) {
            (Some(at), false) => (at + 1) % count,
            (Some(at), true) => (at + count - 1) % count,
            (None, back) => usize::from(back),
        };
        stops.get(target).copied()
    }
}
