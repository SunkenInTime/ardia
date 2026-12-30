use super::*;

const FRAMES: usize = 135;

pub(super) fn film() {
    for (name, appearance) in [("rock-mode-light", "light"), ("rock-mode-dark", "dark")] {
        let cx = headless();
        let host = MockUiHost::fresh();
        let window = host
            .open_window(WindowKind::Incognito, Some("https://example.com/"))
            .expect("a window");
        host.dispatch(Action::UpdateSettings {
            patch: SettingsPatch::new().set("appearance", appearance),
            from_sync: false,
        });
        let mut shot = Shot::show(cx, host, window);
        shot.settle();
        let window = shot.window.clone();
        roll(
            &mut shot,
            Film {
                name,
                lead: None,
                act: Action::NewTab {
                    window,
                    tab: NewTab::default(),
                },
                frames: FRAMES,
                width: 4_000,
                height: 4_000,
            },
        );
    }
}
