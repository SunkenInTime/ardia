use ardia_state::windows::WindowKind;
use ardia_state::{Action, ProfileId};
use gpui::{Context, Window};

use crate::window::browser_window::BrowserWindowView;

impl BrowserWindowView {
    pub(super) fn chosen_profile(&self, arg: Option<&str>) -> Option<ProfileId> {
        arg.map(ProfileId::new)
            .filter(|profile| self.state.profile(profile.as_str()).is_some())
    }

    pub(super) fn open_window(
        &mut self,
        kind: WindowKind,
        chosen: Option<ProfileId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profile = chosen.or_else(|| self.window_profile().filter(|own| !own.is_incognito()));
        if kind == WindowKind::Main {
            self.host.open_home_window(profile);
            self.on_store(ardia_state::Topics::ALL, window, cx);
            return;
        }
        self.dispatch(
            Action::OpenWindow {
                kind,
                profile,
                url: None,
                frame: None,
            },
            window,
            cx,
        );
    }

    pub(super) fn new_window(
        &mut self,
        chosen: Option<ProfileId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match chosen {
            Some(profile) => self.dispatch(
                Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: Some(profile),
                    url: None,
                    frame: None,
                },
                window,
                cx,
            ),
            None => self.open_window(WindowKind::Main, None, window, cx),
        }
    }
}
