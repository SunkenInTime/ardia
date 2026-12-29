use state::WindowId;

impl crate::coordinator::AppCoordinator {
    pub(crate) fn close_little_ardia_for_app_link(&self, window: &WindowId) {
        let little = self
            .store()
            .snapshot()
            .window(window.as_str())
            .is_some_and(|w| w.kind == state::windows::WindowKind::LittleArdia);
        let closing = self.engine_window(window).is_some_and(|engine_window| {
            self.bridge
                .lock()
                .closing_windows
                .contains_key(&engine_window)
        });
        if !little || closing {
            return;
        }
        log::info!("a page in Little Ardia opened another app, so its window closes");
        telemetry::counts::count("little_ardia_app_link_closes");
        ui::UiHost::request_window_close(self, window.clone());
    }
}
