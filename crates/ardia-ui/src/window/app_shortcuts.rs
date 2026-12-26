use std::sync::Arc;

use ardia_state::WindowId;
use ardia_state::actions::Action;
use ardia_state::commands::Command;
use ardia_state::windows::WindowKind;
use gpui::{App, Context, InteractiveElement, Window};

use super::WindowRegistry;
use super::command_home::{
    acts_on_the_front_window, id_opens_its_own_window, id_runs_without_a_window,
};
use crate::host::{UiHost, UtilityWindowKind};
use crate::keybindings::{RunCommand, RunReservedCommand};
use crate::settings::SettingsDestination;

pub const fn window_id(kind: UtilityWindowKind) -> &'static str {
    match kind {
        UtilityWindowKind::Settings => crate::host::SETTINGS_WINDOW_ID,
        UtilityWindowKind::Import => "import",
        UtilityWindowKind::Onboarding => "onboarding",
        UtilityWindowKind::Intro => "intro",
        UtilityWindowKind::PluginInspector => "plugin-inspector",
    }
}

pub fn is_utility_window(id: &str) -> bool {
    [
        UtilityWindowKind::Settings,
        UtilityWindowKind::Import,
        UtilityWindowKind::Onboarding,
        UtilityWindowKind::Intro,
        UtilityWindowKind::PluginInspector,
    ]
    .into_iter()
    .any(|kind| window_id(kind) == id)
}

pub(crate) trait AppShortcuts: Sized + 'static {
    const WINDOW: UtilityWindowKind;

    fn app(&self) -> Arc<dyn UiHost>;

    fn run_own(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool;
}

pub(crate) fn listen<V: AppShortcuts, E: InteractiveElement>(root: E, cx: &mut Context<V>) -> E {
    root.on_action(cx.listener(|view, action: &RunCommand, window, cx| {
        run(view, &action.id, window, cx);
    }))
    .on_action(
        cx.listener(|view, action: &RunReservedCommand, window, cx| {
            run(view, &action.id, window, cx);
        }),
    )
}

fn run<V: AppShortcuts>(view: &mut V, id: &str, window: &mut Window, cx: &mut Context<V>) {
    if view.run_own(id, window, cx) || waits_for_setup(id, cx) {
        return;
    }
    let for_the_front_window =
        Command::parse_id(id).is_some_and(|(command, _)| acts_on_the_front_window(command));
    if for_the_front_window || !pass_on(&view.app(), V::WINDOW, id, cx) {
        cx.propagate();
    }
}

fn waits_for_setup(id: &str, cx: &App) -> bool {
    crate::import::first_setup_open(cx) && id != Command::Quit.id()
}

pub(crate) fn pass_on(
    host: &Arc<dyn UiHost>,
    from: UtilityWindowKind,
    id: &str,
    cx: &mut App,
) -> bool {
    if let Some(target) = Command::parse_id(id)
        .and_then(|(command, arg)| SettingsDestination::from_command(command, arg, None))
    {
        if let Some(destination) = target {
            crate::settings::request(destination, cx);
        }
        host.open_utility_window(UtilityWindowKind::Settings);
        return true;
    }
    let main = host.store().snapshot().main_window_for(None).cloned();
    if let Some(handle) = main.and_then(|main| WindowRegistry::get(&main, cx)) {
        return handle
            .update(cx, |view, window, cx| {
                view.run_command(id, window, cx);
                if !id_opens_its_own_window(id) {
                    window.activate_window();
                }
            })
            .is_ok();
    }
    if id == "newWindow" || id == "newTab" {
        host.dispatch(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        });
        return true;
    }
    let runs = id_runs_without_a_window(id);
    if runs {
        host.run_app_command(WindowId::new(window_id(from)), id);
    }
    runs
}
