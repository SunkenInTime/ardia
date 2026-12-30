use std::sync::Arc;

use gpui::{App, Context, Window};
use state::TabId;

use super::{BrowserWindowView, FocusRestore};

#[track_caller]
pub(super) fn after_two_frames(
    window: &Window,
    restore: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    window.on_next_frame(move |window, _| window.on_next_frame(restore));
}

impl BrowserWindowView {
    pub(super) fn focus_engine_page(
        &mut self,
        tab: TabId,
        restore: FocusRestore,
        window: &mut Window,
        cx: &Context<Self>,
    ) {
        self.owed_page_focus = Default::default();
        let host = Arc::clone(&self.host);
        let page_focus = self.natives.focus_handle(&tab, cx);
        let viewless = self
            .host
            .page_views_never_attach()
            .then(|| cx.weak_entity());
        after_two_frames(window, move |window, cx| {
            let chrome_took_keys = match &viewless {
                Some(view) => !view
                    .read_with(cx, |view, cx| {
                        view.page_keeps_keys_after_commit(&tab, window, cx)
                    })
                    .unwrap_or(false),
                None => page_focus
                    .as_ref()
                    .is_some_and(|handle| !handle.is_focused(window)),
            };
            if chrome_took_keys {
                telemetry::counts::count("page_focus_requests_dropped_for_chrome");
                if let Some(view) = &viewless {
                    let _ = view.update(cx, |view, cx| view.owe_dropped_page_focus(&tab, cx));
                }
                return;
            }
            if window.keys_are_elsewhere() {
                return;
            }
            let took = host.focus_page(tab);
            window.tell_window_manager_focus_moved();
            if let (FocusRestore::WebKit(consent), Some(took)) = (restore, took) {
                let outcome = if took {
                    "webkit_focus_restores"
                } else {
                    "webkit_focus_restores_refused"
                };
                telemetry::counts::add_for(consent.as_ref(), outcome, 1);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    #[gpui::test]
    fn delayed_focus_waits_two_frames_without_changing_draw_demand(cx: &mut gpui::TestAppContext) {
        let visual = cx.add_empty_window();
        for dirty in 0..4 {
            visual.update(|window, cx| {
                window.draw(cx);
                let restored = Rc::new(Cell::new(false));
                let signal = Rc::clone(&restored);
                if dirty & 1 != 0 {
                    window.request_redraw();
                }
                super::after_two_frames(window, move |_, _| signal.set(true));
                let first = window.pending_frame_demand();
                assert_eq!(first.dirty, dirty & 1 != 0);
                assert!(first.next_frame_callbacks > 0);
                assert!(!restored.get());
                if first.dirty {
                    window.draw(cx);
                }
                if dirty & 2 != 0 {
                    window.request_redraw();
                }
                window.simulate_next_frame(cx);
                let second = window.pending_frame_demand();
                assert_eq!(second.dirty, dirty & 2 != 0);
                assert!(second.next_frame_callbacks > 0);
                assert!(!restored.get());
                window.simulate_next_frame(cx);
                assert!(restored.get());
                assert_eq!(window.pending_frame_demand().dirty, second.dirty);
            });
        }
    }
}
