use ardia_state::model::TabPin;
use ardia_state::settings::SettingsPatch;
use ardia_state::{Action, TabId};
use gpui::TestAppContext;

use super::support::{Browser, leak, send_msg, tab_selector};
use crate::msg::Msg;
use crate::sidebar::icon_picker::NO_ROW_ICON;

const SITE: &str = "https://mail.example/";
const LETTERS: &str = "letters";
const EMOJI: &str = "favicon-emoji:\u{2b50}";
const SYMBOL: &str = "favicon-symbol:star";

fn letter_tile(cx: &mut TestAppContext) -> (Browser, TabId) {
    let browser = Browser::open(cx);
    let tile = browser.new_tab(cx, SITE);
    browser.set_pin(cx, &tile, Some(TabPin::TILE));
    browser.new_tab(cx, "https://news.example/");
    browser.patch(
        cx,
        SettingsPatch::new()
            .set("minimalismMode", true)
            .set("minimalismPinnedIcons", "letters"),
    );
    browser.redraw(cx);
    (browser, tile)
}

fn pick(browser: &Browser, cx: &mut TestAppContext, tile: &TabId, name: &str) {
    let command = format!("changeTabIcon:{tile}");
    send_msg(browser, cx, Msg::Command(command.into()));
    browser.redraw(cx);
    assert!(browser.bounds(cx, "icon-picker").is_some(), "it opened");
    browser.typed(cx, name);
    browser.keys(cx, "enter");
    browser.redraw(cx);
    assert!(browser.bounds(cx, "icon-picker").is_none(), "it closed");
}

fn drawn(
    browser: &Browser,
    cx: &mut TestAppContext,
    tile: &TabId,
    letters: &str,
) -> Vec<&'static str> {
    let face = leak(format!("tile-letter-face:{letters}"));
    let mut seen = Vec::from_iter(browser.bounds(cx, face).map(|_| LETTERS));
    for kind in ["tile-icon", "strip-pin-icon"] {
        let Some(place) = browser.bounds(cx, tab_selector(kind, tile)) else {
            continue;
        };
        let glyph = [EMOJI, SYMBOL].into_iter().find(|glyph| {
            let glyph = browser.bounds(cx, glyph);
            glyph.is_some_and(|glyph| place.contains(&glyph.center()))
        });
        seen.push(glyph.unwrap_or("another icon"));
    }
    seen
}

#[gpui::test]
fn an_icon_picked_for_a_letter_tile_is_drawn_in_the_sidebar_and_the_top_strip(
    cx: &mut TestAppContext,
) {
    let (browser, tile) = letter_tile(cx);
    assert_eq!(drawn(&browser, cx, &tile, "M"), [LETTERS]);
    pick(&browser, cx, &tile, "star");
    let state = browser.state();
    let icon = state.tab(tile.as_str()).unwrap().custom_icon.clone();
    assert_eq!(icon.as_deref(), Some("\u{2b50}"), "the choice is saved");
    assert_eq!(drawn(&browser, cx, &tile, "M"), [EMOJI], "sidebar");
    browser.keys(cx, "shift-cmd-s");
    browser.redraw(cx);
    assert_eq!(drawn(&browser, cx, &tile, "M"), [EMOJI], "top strip");
    let reset = Action::SetTabIcon {
        tab: tile.clone(),
        icon: None,
    };
    browser.act(cx, reset);
    browser.redraw(cx);
    assert_eq!(drawn(&browser, cx, &tile, "M"), [LETTERS]);
}

#[gpui::test]
fn an_icon_picked_after_own_letters_replaces_them(cx: &mut TestAppContext) {
    let (browser, tile) = letter_tile(cx);
    let letters = |letters: &str| Action::SetTileLetters {
        tab: tile.clone(),
        letters: Some(letters.to_owned()),
    };
    browser.act(cx, letters("GM"));
    browser.redraw(cx);
    assert_eq!(drawn(&browser, cx, &tile, "GM"), [LETTERS]);
    pick(&browser, cx, &tile, "star");
    assert_eq!(drawn(&browser, cx, &tile, "GM"), [EMOJI]);
    browser.act(cx, letters("AM"));
    browser.redraw(cx);
    assert_eq!(drawn(&browser, cx, &tile, "AM"), [LETTERS]);
}

#[gpui::test]
fn a_tile_draws_its_newest_choice_after_every_order_of_choices(cx: &mut TestAppContext) {
    #[derive(Clone, Copy, Debug)]
    enum Choice {
        Icon(&'static str, Option<&'static str>),
        ResetIcon,
        Letters(&'static str),
        ResetLetters,
    }
    use Choice::{Icon, Letters, ResetIcon, ResetLetters};
    let choices = [
        Icon("symbol:star", Some(SYMBOL)),
        Icon("\u{2b50}", Some(EMOJI)),
        Icon(NO_ROW_ICON, None),
        ResetIcon,
        Letters("GM"),
        ResetLetters,
    ];
    let (browser, tile) = letter_tile(cx);
    for order in 0..choices.len().pow(3) {
        let order = [0, 1, 2].map(|nth| choices[order / choices.len().pow(nth) % choices.len()]);
        let (mut icon, mut letters) = (None, None);
        let no_icon = Action::SetTabIcon {
            tab: tile.clone(),
            icon: None,
        };
        browser.act(cx, no_icon);
        let set_letters = |letters: Option<&str>| Action::SetTileLetters {
            tab: tile.clone(),
            letters: letters.map(str::to_owned),
        };
        browser.act(cx, set_letters(None));
        for choice in order {
            let set_icon = |icon: Option<&str>| Action::SetTabIcon {
                tab: tile.clone(),
                icon: icon.map(str::to_owned),
            };
            let action = match choice {
                Icon(name, glyph) => {
                    icon = glyph;
                    letters = letters.filter(|_| icon.is_none());
                    set_icon(Some(name))
                }
                ResetIcon => {
                    icon = None;
                    set_icon(None)
                }
                Letters(own) => {
                    letters = Some(own);
                    set_letters(Some(own))
                }
                ResetLetters => {
                    letters = None;
                    set_letters(None)
                }
            };
            browser.act(cx, action);
        }
        browser.redraw(cx);
        let expected = icon.filter(|_| letters.is_none()).unwrap_or(LETTERS);
        let own = letters.unwrap_or("M");
        assert_eq!(drawn(&browser, cx, &tile, own), [expected], "{order:?}");
    }
}

#[gpui::test]
fn own_letters_survive_an_icon_picked_where_no_letters_show(cx: &mut TestAppContext) {
    let (browser, tile) = letter_tile(cx);
    let letters = Action::SetTileLetters {
        tab: tile.clone(),
        letters: Some("GM".to_owned()),
    };
    browser.act(cx, letters);
    let logos = SettingsPatch::new().set("minimalismPinnedIcons", "logos");
    browser.patch(cx, logos);
    pick(&browser, cx, &tile, "star");
    assert_eq!(drawn(&browser, cx, &tile, "GM"), [EMOJI]);
    let back = SettingsPatch::new().set("minimalismPinnedIcons", "letters");
    browser.patch(cx, back);
    browser.redraw(cx);
    assert_eq!(drawn(&browser, cx, &tile, "GM"), [LETTERS]);
}

#[gpui::test]
fn the_letters_panel_promises_what_an_empty_field_shows(cx: &mut TestAppContext) {
    let (browser, tile) = letter_tile(cx);
    let site = "tile-letters-site:M";
    for icon in [None, Some(NO_ROW_ICON), Some("symbol:star")] {
        let picked = icon == Some("symbol:star");
        let set = Action::SetTabIcon {
            tab: tile.clone(),
            icon: icon.map(str::to_owned),
        };
        browser.act(cx, set);
        send_msg(&browser, cx, Msg::TileLetters(Some(tile.clone())));
        browser.redraw(cx);
        assert_eq!(browser.bounds(cx, "tile-letters-icon").is_some(), picked);
        assert_eq!(browser.bounds(cx, site).is_some(), !picked);
        for now in [!picked, picked] {
            let set = Action::SetTabIcon {
                tab: tile.clone(),
                icon: now.then(|| "symbol:star".to_owned()),
            };
            browser.act(cx, set);
            browser.redraw(cx);
            assert_eq!(browser.bounds(cx, "tile-letters-icon").is_some(), now);
            assert_eq!(browser.bounds(cx, site).is_some(), !now);
        }
        browser.keys(cx, "enter");
        browser.redraw(cx);
        let expected = if picked { SYMBOL } else { LETTERS };
        assert_eq!(drawn(&browser, cx, &tile, "M"), [expected]);
    }
}
