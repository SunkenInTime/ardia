use crate::click_chain;
use crate::msg::Msg;
use crate::press_telemetry::{TileDoubleClick, note_tile_double_click};
use crate::sidebar::hover_card;
use crate::window::chrome::Chrome;
use crate::window::frozen_page::is_frozen;
use ardia_state::TabId;
use ardia_state::platform::{Platform, PlatformProfile};
use ardia_state::tabs::Tab;
use gpui::{App, ClickEvent, Modifiers, MouseDownEvent, Window};

pub(crate) fn pop_out_press(event: &MouseDownEvent) -> bool {
    pop_out_modifiers(PlatformProfile::current().platform, event.modifiers)
}

fn pop_out_modifiers(platform: Platform, modifiers: Modifiers) -> bool {
    modifiers.number_of_modifiers() == 1
        && crate::keybindings::primary_modifier_on(platform, &modifiers)
}

pub(crate) fn pop_out_on_click(
    c: &Chrome,
    tab: &Tab,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let emit = c.emit.clone();
    let id = tab.id.clone();
    move |event, window, cx| {
        if let ClickEvent::Mouse(click) = event
            && pop_out_press(&click.down)
        {
            emit.send(Msg::PopOutTopApp(id.clone()), window, cx);
        }
    }
}

pub(crate) struct TilePresses {
    target: String,
    tab: TabId,
    on_shown_page: Option<Msg>,
    on_arrived_page: Option<Msg>,
}

impl TilePresses {
    pub(crate) fn on(tab: &Tab, shown: bool) -> TilePresses {
        TilePresses {
            target: click_chain::tab_target(tab),
            tab: tab.id.clone(),
            on_shown_page: refresh_shown(tab, shown),
            on_arrived_page: refresh_shown(tab, false),
        }
    }

    pub(crate) fn count(&self, event: &MouseDownEvent, window: &Window) -> usize {
        click_chain::down(self.tab.as_str(), event, window);
        click_chain::down(&self.target, event, window)
    }

    pub(crate) fn double_click(&self, event: &MouseDownEvent, window: &Window) -> Option<Msg> {
        let page_was_here = click_chain::down(self.tab.as_str(), event, window) > 1;
        let msg = if page_was_here {
            &self.on_shown_page
        } else {
            &self.on_arrived_page
        };
        note_tile_double_click(match msg {
            Some(Msg::Store(_)) => TileDoubleClick::Return,
            Some(_) => TileDoubleClick::Reload,
            None => TileDoubleClick::Fresh,
        });
        msg.clone()
    }
}

fn refresh_shown(tab: &Tab, shown: bool) -> Option<Msg> {
    if hover_card::away_from_pin(tab) {
        Some(Msg::Store(ardia_state::Action::ReturnToPinnedUrl {
            tab: tab.id.clone(),
        }))
    } else if shown && !is_frozen(tab) && !tab.live.loading && !tab.url.is_empty() {
        Some(Msg::Reload {
            tab: tab.id.clone(),
            hard: false,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_app_popout_requires_only_the_platform_shortcut_key() {
        for platform in [Platform::Mac, Platform::Windows, Platform::Linux] {
            let accepts = |modifiers| pop_out_modifiers(platform, modifiers);
            assert_eq!(accepts(Modifiers::command()), platform == Platform::Mac);
            assert_eq!(accepts(Modifiers::control()), platform != Platform::Mac);
            assert!(!accepts(Modifiers::command_shift()));
            assert!(!accepts(Modifiers::control_shift()));
            assert!(!accepts(Modifiers::none()));
        }
    }
}
