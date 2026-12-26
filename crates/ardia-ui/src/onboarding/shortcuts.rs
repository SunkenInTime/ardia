use std::sync::Arc;

use gpui::{Context, Window};

use super::OnboardingWindowView;
use crate::host::{UiHost, UtilityWindowKind};
use crate::window::app_shortcuts::AppShortcuts;

impl AppShortcuts for OnboardingWindowView {
    const WINDOW: UtilityWindowKind = UtilityWindowKind::Onboarding;

    fn app(&self) -> Arc<dyn UiHost> {
        self.host.clone()
    }

    fn run_own(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match id {
            "onboarding:next" => self.forward(window, cx),
            "onboarding:back" => self.back(window, cx),
            "onboarding:skip" => self.skip(false, window, cx),
            "onboarding:done" => self.finish(window, cx),
            "std:closeWindow:" | "closeTab" => window.remove_window(),
            _ => return false,
        }
        true
    }
}
