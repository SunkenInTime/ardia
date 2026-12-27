use gpui::{Context, InteractiveElement, Window};

use super::LittleSearchView;
use crate::keybindings::RunCommand;

pub(crate) const KEY_CONTEXT: &str = "LittleArdiaSearch";

pub(super) fn listen<E: InteractiveElement>(root: E, cx: &mut Context<LittleSearchView>) -> E {
    root.key_context(KEY_CONTEXT).on_action(cx.listener(run))
}

fn run(
    bar: &mut LittleSearchView,
    action: &RunCommand,
    window: &mut Window,
    _: &mut Context<LittleSearchView>,
) {
    let held = gpui::key_repeats() || window.last_key_down_held() == Some(true);
    if !held {
        bar.host.run_app_command(bar.window_id.clone(), &action.id);
    }
}
