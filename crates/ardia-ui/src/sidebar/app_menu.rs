use ardia_state::BrowserState;
use ardia_state::commands::Command;
use ardia_state::platform::PlatformCapabilities;
use ardia_state::shortcuts::Platform;
use ardia_state::windows::BrowserWindow;

use crate::keybindings::hint;
use crate::msg::{MenuTarget, Msg};
use crate::popovers::context_menu::{MenuEntry, MenuItem};
use crate::popovers::menu_items::browser_layout_items;
use crate::primitives::controls::IconButton;
use crate::primitives::icons::Icon;

pub fn shown_on(platform: Platform) -> bool {
    PlatformCapabilities::for_os(platform).app_menu_button()
}

pub fn button(
    emit: &crate::msg::Emit,
    p: &crate::look::Palette,
    glyph_icon: Icon,
    size: f32,
    radius: f32,
    glyph: f32,
    keyboard_anchor: impl Fn() -> gpui::Point<gpui::Pixels> + 'static,
) -> IconButton {
    let emit = emit.clone();
    IconButton::new("app-menu-button", glyph_icon, p)
        .square(size, radius)
        .glyph(glyph)
        .tooltip("Menu", p)
        .on_click(move |event, window, cx| {
            let at = match event {
                gpui::ClickEvent::Keyboard(_) => keyboard_anchor(),
                _ if crate::window::caption_buttons::platform() == Platform::Windows => {
                    keyboard_anchor()
                }
                _ => event.position(),
            };
            emit.send(Msg::Menu(Some((MenuTarget::App, at))), window, cx)
        })
}

fn item(state: &BrowserState, command: Command, symbol: &'static str) -> MenuEntry {
    let id = command.id();
    MenuItem::new(id, command.title(None))
        .symbol(symbol)
        .shortcut(hint(state, id))
        .msg(Msg::command(id))
        .entry()
}

pub fn app_menu(state: &BrowserState, window: &BrowserWindow) -> Vec<MenuEntry> {
    vec![
        item(state, Command::NewTab, "plus.app"),
        item(state, Command::NewWindow, "macwindow.badge.plus"),
        item(state, Command::NewIncognitoWindow, "eyeglasses"),
        item(state, Command::ReopenClosedTab, "arrow.uturn.backward"),
        MenuEntry::Separator,
        item(state, Command::ShowHistory, "clock"),
        item(state, Command::ManageBookmarks, "bookmark"),
        item(state, Command::Downloads, "arrow.down.circle"),
        item(state, Command::ManageExtensions, "puzzlepiece.extension"),
        MenuEntry::Separator,
        MenuEntry::submenu(
            "browserLayout",
            "Browser Layout",
            Some(Icon::SidebarLeft),
            browser_layout_items(state, window),
        ),
        MenuEntry::Separator,
        item(state, Command::FindInPage, "magnifyingglass"),
        item(state, Command::Print, "printer"),
        item(
            state,
            Command::DevTools,
            "chevron.left.forwardslash.chevron.right",
        ),
        MenuEntry::Separator,
        item(state, Command::ImportBrowserData, "arrow.down.doc"),
        item(state, Command::OpenSettings, "gearshape"),
        MenuEntry::submenu(
            "help",
            "Help",
            None,
            vec![
                item(state, Command::KeyboardShortcuts, "keyboard"),
                item(state, Command::ReleaseNotes, "sparkles"),
                item(state, Command::CopyDiagnostics, "clipboard"),
                item(state, Command::ReportProblem, "exclamationmark.triangle"),
                MenuEntry::Separator,
                MenuItem::new("about", "About Ardia")
                    .symbol("info.circle")
                    .msg(Msg::command("about"))
                    .entry(),
            ],
        )
        .symbol("questionmark.circle"),
        MenuEntry::Separator,
        item(state, Command::Quit, "power"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_and_linux_get_an_app_menu_and_the_mac_keeps_its_menu_bar() {
        assert!(shown_on(Platform::Windows));
        assert!(shown_on(Platform::Linux));
        assert!(!shown_on(Platform::Mac));
    }
}
