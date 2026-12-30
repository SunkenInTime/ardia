use std::sync::atomic::{AtomicU64, Ordering};

use state::{TabId, WindowId};

const LITTLE_ARDIA_ESCAPE: &str = "little_ardia_escape";

static SKIPPED_THIS_LAUNCH: AtomicU64 = AtomicU64::new(0);

pub(crate) fn little_ardia_escape_skipped(window: &WindowId, tab: Option<&TabId>) -> u64 {
    telemetry::counts::count("little_ardia_escape_bridge_busy_skipped");
    let skipped = SKIPPED_THIS_LAUNCH.fetch_add(1, Ordering::Relaxed) + 1;
    log::warn!(
        "{}",
        skipped_message(LITTLE_ARDIA_ESCAPE, window, tab, skipped)
    );
    skipped
}

fn skipped_message(callback: &str, window: &WindowId, tab: Option<&TabId>, skipped: u64) -> String {
    format!(
        "engine callback skipped: bridge busy (callback={callback} window={} tab={} skipped_this_launch={skipped})",
        window.as_str(),
        tab.map_or("none", TabId::as_str),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_skip_names_the_callback_window_tab_and_launch_count_and_nothing_else() {
        let window = WindowId::new("w-3");
        let tab = TabId::new("t-9");
        assert_eq!(
            skipped_message("little_ardia_escape", &window, Some(&tab), 2),
            "engine callback skipped: bridge busy (callback=little_ardia_escape window=w-3 tab=t-9 skipped_this_launch=2)"
        );
        assert_eq!(
            skipped_message("little_ardia_escape", &window, None, 1),
            "engine callback skipped: bridge busy (callback=little_ardia_escape window=w-3 tab=none skipped_this_launch=1)"
        );
    }

    #[test]
    fn each_skip_in_a_launch_is_numbered_one_after_another() {
        let window = WindowId::new("w-3");
        let first = little_ardia_escape_skipped(&window, None);
        let second = little_ardia_escape_skipped(&window, None);
        assert!(second > first);
    }
}
