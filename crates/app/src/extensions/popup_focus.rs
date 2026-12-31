use engine::{EngineTabId, NativeViewHandle, TabCommand, ViewToken};
use state::WindowId;

use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn focus_extension_view(&self, window: &WindowId, view: ViewToken) -> Option<()> {
        let (popup, panel) = {
            let bridge = self.bridge.lock();
            (
                bridge
                    .popups
                    .get(window)
                    .filter(|entry| entry.sized)
                    .map(|entry| entry.engine_tab),
                bridge
                    .side_panels
                    .get(window)
                    .filter(|entry| !entry.hidden)
                    .and_then(|entry| entry.engine_tab),
            )
        };
        let shown = |tab: EngineTabId| self.held_page_view(tab);
        let candidates = [popup, panel]
            .into_iter()
            .flatten()
            .map(|tab| (tab, shown(tab)));
        let Some(target) = focus_target(candidates, view) else {
            telemetry::counts::count("extension_view_focus_dropped_for_replaced");
            return None;
        };
        if let Err(problem) = self.engine()?.tab_command(target, TabCommand::Focus) {
            log::debug!("the extension view on {window} couldn't take focus: {problem}");
        }
        Some(())
    }
}

fn focus_target(
    candidates: impl IntoIterator<Item = (EngineTabId, Option<NativeViewHandle>)>,
    asked: ViewToken,
) -> Option<EngineTabId> {
    candidates
        .into_iter()
        .find(|(_, shown)| shown.map(NativeViewHandle::token) == Some(asked))
        .map(|(tab, _)| tab)
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;

    use engine::mock::MockCall;
    use engine::{EngineBackend, EngineEvent, Size};
    use gpui::{AppContext as _, TestAppContext};
    use serde_json::json;

    use super::*;
    use crate::tab_lifecycle::tests::World;

    fn tab(raw: u64) -> EngineTabId {
        EngineTabId::from_raw(raw).expect("a nonzero id")
    }

    #[gpui::test]
    fn an_extension_shortcut_focuses_its_popup_without_a_click(cx: &mut TestAppContext) {
        let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::on(EngineBackend::Mac, 0, |_| {});
        let owner = world.app.store().snapshot().window_order[0].clone();
        let page = world.engine_tab(&world.front);
        let handle = cx.update(|cx| {
            ui::bind_global_keybindings(cx);
            ui::open_browser_window(
                world.app.clone(),
                ui::OpenWindowTarget {
                    window_id: owner.clone(),
                    ..Default::default()
                },
                cx,
            )
            .expect("the browser window opens")
        });
        cx.update_window(handle, |_, window, _| window.activate_window())
            .unwrap();
        let settle = |cx: &mut TestAppContext| {
            for _ in 0..4 {
                world.pump();
                cx.run_until_parked();
                cx.update_window(handle, |_, window, cx| window.simulate_next_frame(cx))
                    .unwrap();
            }
            cx.run_until_parked();
        };
        let focused = || {
            world
                .engine
                .take_calls()
                .into_iter()
                .filter_map(|call| match call {
                    MockCall::Tab(tab, TabCommand::Focus) => Some(tab),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        settle(cx);
        world.engine.take_calls();
        world
            .engine
            .set_extension_popup("search", Some("chrome-extension://search/popup.html"));
        world.engine.emit(EngineEvent::ExtensionActionShortcut {
            tab: Some(page),
            shortcut: json!({"extensionId": "search"}),
        });
        settle(cx);
        let popup = world.app.bridge.lock().popups[&owner].engine_tab;
        assert_ne!(popup, page);
        assert!(
            !focused().contains(&popup),
            "the measuring popup is invisible"
        );

        world.engine.emit(EngineEvent::PreferredSizeChanged {
            tab: popup,
            size: Size {
                width: 320.,
                height: 200.,
            },
            content_scale: None,
        });
        settle(cx);
        assert_eq!(focused(), [popup], "the popup gets the first typed keys");
        world.app.close_popup(&owner);
        settle(cx);
        assert_eq!(focused(), [page], "closing the popup restores page focus");
    }

    #[test]
    fn a_deferred_focus_only_reaches_the_extension_view_it_was_meant_for() {
        let first = NativeViewHandle(0x5100 as *mut c_void);
        let replacement = NativeViewHandle(0x5200 as *mut c_void);
        let panel = NativeViewHandle(0x6100 as *mut c_void);
        let asked = first.token();

        assert_eq!(focus_target([(tab(7), Some(first))], asked), Some(tab(7)));
        assert_eq!(
            focus_target([(tab(7), Some(replacement))], asked),
            None,
            "a shown replacement ignores the focus asked for the popup it replaced"
        );
        assert_eq!(focus_target([(tab(7), None)], asked), None);
        assert_eq!(
            focus_target([], asked),
            None,
            "a popup still measuring itself or a hidden side panel is never a candidate"
        );
        assert_eq!(
            focus_target(
                [(tab(7), Some(first)), (tab(9), Some(panel))],
                panel.token()
            ),
            Some(tab(9)),
            "the side panel's web contents take the focus asked for the side panel"
        );
        assert_eq!(
            focus_target([(tab(7), Some(first)), (tab(9), Some(panel))], asked),
            Some(tab(7)),
            "a popup over a side panel takes the focus asked for the popup"
        );
    }
}
