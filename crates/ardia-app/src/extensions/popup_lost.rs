use ardia_engine::{BrowserEngine, EngineTabId, TabCommand};

use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(super) fn close_popup_page(&self, engine: &dyn BrowserEngine, popup: EngineTabId) {
        let closed = engine.tab_command(popup, TabCommand::CloseNow);
        if let Err(problem) = &closed {
            log::debug!("the extension popup {popup} didn't close: {problem}");
        }
        if closed.map_or_else(|problem| problem.is_gone(), |()| true) {
            self.post(move |app| app.popup_tab_gone(popup));
        }
    }

    pub(crate) fn forget_lost_popups(&self, engine: &dyn BrowserEngine) {
        let mut lost = self.bridge.lock().popup_tabs.clone();
        lost.retain(
            |popup, _| matches!(engine.tab_info(*popup), Err(problem) if problem.is_gone()),
        );
        for (popup, window) in lost {
            self.take_down_popup(&window, popup);
            self.post(move |app| app.popup_tab_gone(popup));
        }
    }
}

#[cfg(test)]
mod tests {
    use ardia_engine::mock::MockCall;
    use ardia_engine::{
        BrowserEngine as _, EngineBackend, EngineEvent, ExtensionViewKind, TabCommand,
    };
    use serde_json::json;

    use ardia_state::actions::Action;
    use ardia_state::windows::WindowKind;

    use crate::tab_lifecycle::tests::World;

    #[test]
    fn a_popup_whose_end_was_dropped_with_other_events_is_forgotten() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::on(EngineBackend::Windows, 0, |_| {});
        let app = &world.app;
        world
            .engine
            .set_extension_popup("alpha", Some("chrome-extension://alpha/popup.html"));
        let first = app.store().snapshot().window_order[0].clone();
        let profile = app.store().snapshot().profile_order[0].clone();
        let opened = app
            .store()
            .dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: Some(profile),
                url: None,
                frame: None,
            })
            .unwrap();
        let second = opened.window.unwrap();
        world.pump();
        app.open_extension_popup(&first, &world.front, "alpha", None, None);
        app.open_extension_popup(&second, &opened.tab.unwrap(), "alpha", None, None);
        world.pump();
        let popup_of = |window| app.bridge.lock().popups[window].engine_tab;
        let (lost, kept) = (popup_of(&first), popup_of(&second));
        world.engine.remove_tab_losing_its_events(lost);
        world.engine.emit(EngineEvent::EventsDropped {
            count: 8,
            resync: true,
        });
        world.pump();
        let bridge = app.bridge.lock();
        assert!(!bridge.popups.contains_key(&first));
        assert!(!bridge.popup_tabs.contains_key(&lost) && !bridge.strip_tabs.contains_key(&lost));
        assert_eq!(bridge.popups[&second].engine_tab, kept);
        assert_eq!(bridge.popup_tabs.get(&kept), Some(&second));
    }

    #[test]
    fn a_popup_that_came_and_went_behind_a_flood_is_never_listed() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::on(EngineBackend::Windows, 2, |_| {});
        let app = &world.app;
        let url = Some("chrome-extension://alpha/popup.html");
        world.engine.set_extension_popup("alpha", url);
        let before = app.store().snapshot();
        let strips = app.bridge.lock().strip_tabs.clone();
        world.engine.emit(EngineEvent::EventsDropped {
            count: 8,
            resync: true,
        });
        let window = &before.window_order[0];
        app.open_extension_popup(window, &world.front, "alpha", None, None);
        let popup = app.bridge.lock().popups[window].engine_tab;
        world
            .engine
            .tab_command(popup, TabCommand::CloseNow)
            .unwrap();
        world.pump();
        let after = app.store().snapshot();
        assert_eq!(after.tabs, before.tabs);
        assert_eq!(after.windows, before.windows);
        let bridge = app.bridge.lock();
        assert!(bridge.popups.is_empty() && bridge.popup_tabs.is_empty());
        assert_eq!(bridge.strip_tabs, strips);
    }

    #[test]
    fn a_shortcut_right_behind_lost_events_opens_the_popup_again() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::on(EngineBackend::Windows, 0, |_| {});
        let app = &world.app;
        let url = Some("chrome-extension://alpha/popup.html");
        world.engine.set_extension_popup("alpha", url);
        let window = app.store().snapshot().window_order[0].clone();
        app.open_extension_popup(&window, &world.front, "alpha", None, None);
        world.pump();
        let lost = app.bridge.lock().popups[&window].engine_tab;
        world.engine.remove_tab_losing_its_events(lost);
        world.engine.emit(EngineEvent::EventsDropped {
            count: 8,
            resync: true,
        });
        let shortcut = json!({ "extensionId": "alpha" });
        world.engine.emit(EngineEvent::ExtensionActionShortcut {
            tab: app.engine_tab(&world.front),
            shortcut,
        });
        world.pump();
        let bridge = app.bridge.lock();
        let popup = bridge.popups[&window].engine_tab;
        assert_ne!(popup, lost);
        assert!(world.engine.live_tabs().contains(&popup));
        assert!(bridge.popup_tabs.keys().eq([&popup]));
    }

    #[test]
    fn a_popup_whose_close_is_never_reported_is_forgotten() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(0);
        let app = &world.app;
        let window = app.store().snapshot().window_order[0].clone();
        let opened = world
            .engine
            .open_extension_view(
                app.engine_window(&window).unwrap(),
                app.engine_tab(&world.front).unwrap(),
                "chrome-extension://alpha/popup.html",
                app.engine_profile_of(&world.front).unwrap(),
                ExtensionViewKind::Popup { request: None },
            )
            .unwrap()
            .expect("a popup");
        app.bridge.lock().popup_tabs.insert(opened, window);
        app.close_popup_page(world.engine.as_ref(), opened);
        drop(app.feed.take_counted());
        assert!(!world.engine.live_tabs().contains(&opened));
        world.pump();
        assert!(app.bridge.lock().popup_tabs.is_empty());
    }

    #[test]
    fn a_popup_closed_in_the_round_that_opened_it_is_never_listed() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::on(EngineBackend::Windows, 0, |_| {});
        let app = &world.app;
        let url = Some("chrome-extension://alpha/popup.html");
        world.engine.set_extension_popup("alpha", url);
        let tab = app.engine_tab(&world.front);
        let pages = world.engine.live_tabs();
        let before = app.store().snapshot();
        let strips = app.bridge.lock().strip_tabs.clone();
        let shortcut = json!({ "extensionId": "alpha" });
        world.engine.emit(EngineEvent::ExtensionActionPopup {
            tab,
            popup: shortcut.clone(),
        });
        world
            .engine
            .emit(EngineEvent::ExtensionActionShortcut { tab, shortcut });
        world.pump();
        let closed = |call: &&MockCall| matches!(call, MockCall::Tab(_, TabCommand::CloseNow));
        assert_eq!(world.engine.calls().iter().filter(closed).count(), 1);
        assert_eq!(world.engine.live_tabs(), pages);
        let after = app.store().snapshot();
        assert_eq!(after.tabs, before.tabs);
        assert_eq!(after.windows, before.windows);
        let bridge = app.bridge.lock();
        assert!(bridge.popups.is_empty() && bridge.popup_tabs.is_empty());
        assert_eq!(bridge.strip_tabs, strips);
    }
}
