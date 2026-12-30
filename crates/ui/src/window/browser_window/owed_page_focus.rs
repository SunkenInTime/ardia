use engine::NativeViewHandle;
use gpui::{App, Context, Focusable as _, Window};
use state::TabId;
use state::tabs::Tab;

use super::{BrowserWindowView, FocusRestore};
use crate::window::native_views::NativeViews;

#[derive(Default)]
pub(super) struct OwedPageFocus(Option<TabId>);

impl BrowserWindowView {
    fn overlay_covers_page(&self) -> bool {
        self.overlay_state.occludes_page
            || self
                .state
                .window(self.window_id.as_str())
                .is_some_and(|browser| browser.chrome.popover.is_some())
    }

    pub(super) fn may_attach(&self, view: NativeViewHandle, tab: &Tab, cx: &App) -> bool {
        NativeViews::owner_of(view, cx) == Some(self.gpui_window) || !self.has_moved_away(tab)
    }

    fn has_moved_away(&self, tab: &Tab) -> bool {
        let newest = self.host.store().snapshot();
        let listed = newest.tab(tab.id.as_str());
        listed.is_some_and(|now| now.window_id != tab.window_id)
    }

    pub(super) fn picture_left_without_focus(&self, window: &Window, cx: &App) -> bool {
        let shown = self.page_focus_target();
        let is_picture = shown.is_some_and(|tab| crate::window::frozen_page::is_frozen(&tab));
        is_picture && window.focused(cx).is_none()
    }

    pub(super) fn owe_page_focus(&mut self, tab: &TabId, cx: &App) -> bool {
        let owes = !self.removed
            && !self.menu_blocks_commit_focus(cx)
            && self.overlay_covers_page()
            && self.page_focus_target().is_some_and(|page| page.id == *tab);
        if owes {
            self.owed_page_focus.0 = Some(tab.clone());
        }
        owes
    }

    pub(super) fn owe_dropped_page_focus(&mut self, tab: &TabId, cx: &App) {
        if !self.owe_page_focus(tab, cx)
            && self.menu_or_prompt_holds_keys(cx)
            && !self.commit_refocus_after_menu.contains(tab)
        {
            self.commit_refocus_after_menu.push(tab.clone());
        }
    }

    pub(super) fn owe_page_focus_or_leave_to_chrome(&mut self, tab: &TabId, cx: &App) {
        if !self.owe_page_focus(tab, cx) {
            self.defer_commit_refocus_or_leave_to_chrome(tab.clone(), cx);
        }
    }

    pub(super) fn settle_owed_page_focus(&self, window: &Window, cx: &mut Context<Self>) {
        if self.owed_page_focus.0.is_none()
            || self.overlay_covers_page()
            || self.menu_or_prompt_holds_keys(cx)
            || !window.is_window_active()
        {
            return;
        }
        cx.defer_in(window, |view, window, cx| {
            let Some(tab) = view.owed_page_focus.0.take() else {
                return;
            };
            let shown = view.page_focus_target().is_some_and(|page| page.id == tab);
            if shown && view.page_keeps_keys_after_commit(&tab, window, cx) {
                view.focus_engine_page(tab, FocusRestore::None, window, cx);
            } else if shown {
                view.owe_page_focus(&tab, cx);
            }
        });
    }

    pub(super) fn take_back_lost_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.focused_element_left_the_frame() || self.natives.holds_focus(window, cx) {
            return;
        }
        cx.defer_in(window, |view, window, cx| {
            let focus_came_back = window
                .focused(cx)
                .is_some_and(|focused| focused == view.focus || focused.is_rendered(window));
            if view.removed || focus_came_back {
                return;
            }
            telemetry::counts::count("window_took_back_lost_focus");
            window.focus(&view.focus, cx);
            view.focus_tab = None;
            view.restore_page_focus(window, cx);
        });
    }

    pub(crate) fn retain_split_empty_panes(
        &mut self,
        kept: &[TabId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gone_pane_held_focus = self.split_empty.panes.iter().any(|(id, pane)| {
            !kept.contains(id) && pane.panel.input.focus_handle(cx).is_focused(window)
        });
        if gone_pane_held_focus {
            window.focus(&self.focus, cx);
            self.focus_tab = None;
        }
        self.split_empty.panes.retain(|id, _| kept.contains(id));
    }

    pub(super) fn take_commit_refocus_in_flight(&mut self, tab: &TabId) -> bool {
        let Some(index) = self.commit_refocus_in_flight.iter().position(|t| t == tab) else {
            return false;
        };
        self.commit_refocus_in_flight.swap_remove(index);
        true
    }
}
