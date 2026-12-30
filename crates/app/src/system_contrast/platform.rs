pub(crate) fn display_options() -> ui::look::DisplayOptions {
    ui::look::DisplayOptions {
        increase_contrast: false,
        reduce_transparency: false,
    }
}

pub(crate) fn observe(
    _cx: &gpui::App,
    weak: std::sync::Weak<crate::coordinator::AppCoordinator>,
) -> (ui::look::DisplayOptions, bool) {
    crate::platform::observe_contrast(weak);
    (display_options(), false)
}
