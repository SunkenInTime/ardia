use std::collections::HashMap;

use gpui::{Context, Focusable, Window};
use state::windows::CommandBarState;
use state::{Action, BrowserState, WindowId};
use telemetry::consent::Consent;
use telemetry::counts::add_for;

use crate::window::browser_window::BrowserWindowView;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenBar {
    pub window: WindowId,
    pub new_tab: bool,
}

pub fn open_bars(state: &BrowserState) -> Vec<OpenBar> {
    state
        .windows
        .iter()
        .filter(|(_, w)| w.chrome.command_bar.open)
        .map(|(id, w)| OpenBar {
            window: id.clone(),
            new_tab: w.chrome.command_bar.new_tab.is_some(),
        })
        .collect()
}

#[derive(Default)]
pub struct BarKeyLoss {
    held: HashMap<WindowId, Option<Consent>>,
}

impl gpui::Global for BarKeyLoss {}

impl BarKeyLoss {
    pub fn held(&self) -> Vec<WindowId> {
        let mut held: Vec<WindowId> = self.held.keys().cloned().collect();
        held.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        held
    }

    pub fn lost_key(&mut self, window: &WindowId, bar_field_focused: bool) -> bool {
        if !bar_field_focused {
            return false;
        }
        let consent = telemetry::consent_now();
        add_for(consent.as_ref(), "command_bar_key_loss_holds", 1);
        self.held.insert(window.clone(), consent);
        true
    }

    pub fn became_key(
        &mut self,
        window: &WindowId,
        field_restored: bool,
        bars: &[OpenBar],
    ) -> Vec<WindowId> {
        let mut close: Vec<WindowId> = bars
            .iter()
            .filter(|bar| bar.new_tab && &bar.window != window)
            .map(|bar| bar.window.clone())
            .collect();
        for other in &close {
            self.dismissed(other);
        }
        let others: Vec<WindowId> = self
            .held
            .keys()
            .filter(|id| *id != window)
            .cloned()
            .collect();
        for other in others {
            let consent = self.held.remove(&other).flatten();
            if bars.iter().any(|bar| bar.window == other) {
                add_for(consent.as_ref(), "command_bar_key_loss_closes", 1);
                close.push(other);
            }
        }
        if let Some(consent) = self.held.remove(window) {
            if field_restored {
                add_for(consent.as_ref(), "command_bar_focus_restores", 1);
            } else if bars.iter().any(|bar| &bar.window == window) {
                add_for(consent.as_ref(), "command_bar_key_loss_closes", 1);
                close.push(window.clone());
            }
        }
        close
    }

    pub fn screen_locked(&mut self, bars: &[OpenBar]) -> Vec<WindowId> {
        let close: Vec<WindowId> = bars
            .iter()
            .filter(|bar| bar.new_tab)
            .map(|bar| bar.window.clone())
            .collect();
        for window in &close {
            self.dismissed(window);
        }
        close
    }

    pub fn dismissed(&mut self, window: &WindowId) {
        if let Some(consent) = self.held.remove(window) {
            add_for(consent.as_ref(), "command_bar_key_loss_closes", 1);
        }
    }

    pub fn forget(&mut self, window: &WindowId) {
        self.held.remove(window);
    }
}

impl BrowserWindowView {
    pub(crate) fn bar_key_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.panel.is_open()
            && !self.panel.is_hero()
            && self.panel.input.focus_handle(cx).is_focused(window);
        if !window.is_window_active() {
            cx.default_global::<BarKeyLoss>()
                .lost_key(&self.window_id, field);
            return;
        }
        let bars = open_bars(&self.host.store().snapshot());
        let close = cx
            .default_global::<BarKeyLoss>()
            .became_key(&self.window_id, field, &bars);
        for id in close {
            if id == self.window_id {
                self.close_panel(window, cx);
            } else {
                self.host.dispatch(Action::SetCommandBar {
                    window: id,
                    state: CommandBarState::default(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(id: &str, new_tab: bool) -> OpenBar {
        OpenBar {
            window: WindowId::new(id),
            new_tab,
        }
    }

    #[test]
    fn a_key_loss_keeps_the_bar_and_a_return_with_its_field_gives_it_back() {
        let a = WindowId::new("a");
        let mut loss = BarKeyLoss::default();
        assert!(loss.lost_key(&a, true));
        assert_eq!(loss.held(), vec![a.clone()]);
        assert!(loss.became_key(&a, true, &[bar("a", true)]).is_empty());
        assert!(loss.held().is_empty());
    }

    #[test]
    fn an_unfocused_bar_is_never_held() {
        let a = WindowId::new("a");
        let mut loss = BarKeyLoss::default();
        assert!(!loss.lost_key(&a, false));
        assert!(loss.held().is_empty());
    }

    #[test]
    fn returning_through_another_ardia_window_closes_the_held_bar() {
        let (a, b) = (WindowId::new("a"), WindowId::new("b"));
        let mut loss = BarKeyLoss::default();
        loss.lost_key(&a, true);
        assert_eq!(
            loss.became_key(&b, false, &[bar("a", false)]),
            vec![a.clone()]
        );
        assert!(loss.held().is_empty());
        assert!(loss.became_key(&a, false, &[]).is_empty());
    }

    #[test]
    fn another_window_taking_key_closes_every_other_new_tab_bar_once() {
        let (a, b) = (WindowId::new("a"), WindowId::new("b"));
        let mut loss = BarKeyLoss::default();
        loss.lost_key(&a, true);
        let close = loss.became_key(&b, false, &[bar("a", true), bar("b", true)]);
        assert_eq!(close, vec![a]);
        assert!(loss.held().is_empty());
    }

    #[test]
    fn a_held_bar_whose_field_did_not_come_back_closes_when_its_window_returns() {
        let a = WindowId::new("a");
        let mut loss = BarKeyLoss::default();
        loss.lost_key(&a, true);
        assert_eq!(
            loss.became_key(&a, false, &[bar("a", false)]),
            vec![a.clone()]
        );
        assert!(loss.held().is_empty());
    }

    #[test]
    fn a_held_bar_closed_meanwhile_is_dropped_without_a_close() {
        let a = WindowId::new("a");
        let mut loss = BarKeyLoss::default();
        loss.lost_key(&a, true);
        assert!(loss.became_key(&a, false, &[]).is_empty());
        assert!(loss.held().is_empty());
    }

    #[test]
    fn the_screen_locking_closes_new_tab_bars_and_keeps_address_bars() {
        let (a, b) = (WindowId::new("a"), WindowId::new("b"));
        let mut loss = BarKeyLoss::default();
        loss.lost_key(&a, true);
        loss.lost_key(&b, true);
        assert_eq!(
            loss.screen_locked(&[bar("a", true), bar("b", false)]),
            vec![a]
        );
        assert_eq!(loss.held(), vec![b]);
    }

    #[test]
    fn a_closed_window_forgets_its_hold() {
        let a = WindowId::new("a");
        let mut loss = BarKeyLoss::default();
        loss.lost_key(&a, true);
        loss.forget(&a);
        assert!(loss.held().is_empty());
    }
}
