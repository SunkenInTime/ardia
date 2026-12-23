use ardia_engine::Rect;
use ardia_state::TabId;
use gpui::{
    Anchor, AnyElement, Context, MouseButton, ParentElement, SharedString, Styled, Window,
    anchored, deferred, div, point, prelude::*,
};

use crate::msg::{MenuTarget, Msg};
use crate::popovers::context_menu::MenuEntry;
use crate::primitives::controls::{MenuRow, popover};
use crate::primitives::icons::Icon;
use crate::scale::px;
use crate::window::browser_window::BrowserWindowView;
use crate::window::chrome::Chrome;

const LIST_PADDING: f32 = 4.0;
const ROW_HEIGHT: f32 = 34.0;
const FIELD_GAP: f64 = 4.0;
const MIN_WIDTH: f64 = 240.0;
const MAX_WIDTH: f64 = 420.0;

#[derive(Clone, Debug, PartialEq)]
pub struct PageSuggestion {
    pub title: String,
    pub detail: String,
    pub symbol: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageSuggestions {
    pub tab: TabId,
    pub slot: Rect,
    pub field: Rect,
    pub rows: Vec<PageSuggestion>,
    pub selected: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    x: f64,
    y: f64,
    width: f64,
    above: bool,
}

fn placement(shown: &PageSuggestions, scale: f64, height: f64, viewport: f64) -> Placement {
    let left = shown.slot.x / scale + shown.field.x;
    let top = shown.slot.y / scale + shown.field.y;
    let bottom = top + shown.field.height;
    let above = bottom + FIELD_GAP + height > viewport && top - FIELD_GAP - height >= 0.0;
    Placement {
        x: left,
        y: if above {
            top - FIELD_GAP
        } else {
            bottom + FIELD_GAP
        },
        width: shown.field.width.clamp(MIN_WIDTH, MAX_WIDTH),
        above,
    }
}

pub fn page_suggestions(c: &Chrome, shown: &PageSuggestions, window: &Window) -> AnyElement {
    let ui = f64::from(crate::scale::current());
    let rows = shown.rows.len() as f64;
    let height = (rows * f64::from(ROW_HEIGHT) + 2.0 * f64::from(LIST_PADDING)) * ui;
    let at = placement(
        shown,
        f64::from(window.scale_factor()),
        height,
        f64::from(f32::from(window.viewport_size().height)),
    );
    let mut list =
        popover("page-suggestions", c.p.glass, (at.width / ui) as f32, c.p).p(px(LIST_PADDING));
    for (index, row) in shown.rows.iter().enumerate() {
        let host = c.host.clone();
        let mut line = MenuRow::raw(
            SharedString::from(format!("page-suggestion:{index}")),
            SharedString::from(row.title.clone()),
            c.p,
        )
        .selected(shown.selected == Some(index))
        .disabled(!row.enabled);
        if !row.detail.is_empty() {
            line = line.trailing(SharedString::from(row.detail.clone()));
        }
        if let Some(glyph) = Icon::from_symbol(&row.symbol) {
            line = line.icon(glyph);
        }
        let hovering = c.host.clone();
        list = list.child(
            div()
                .id(SharedString::from(format!("page-suggestion-row:{index}")))
                .on_hover(move |over, _, _| {
                    if *over {
                        hovering.hover_page_suggestion(index);
                    }
                })
                .capture_any_mouse_down(move |event, _, cx| {
                    if event.button == MouseButton::Left {
                        cx.stop_propagation();
                        host.pick_page_suggestion(index);
                    }
                })
                .child(line),
        );
    }
    deferred(
        anchored()
            .anchor(if at.above {
                Anchor::BottomLeft
            } else {
                Anchor::TopLeft
            })
            .position(point(gpui::px(at.x as f32), gpui::px(at.y as f32)))
            .snap_to_window()
            .child(list),
    )
    .with_priority(3)
    .into_any_element()
}

pub(crate) fn web_page_entries(c: &Chrome, menu: u64) -> Vec<MenuEntry> {
    c.host.web_page_menu(menu)
}

impl BrowserWindowView {
    pub fn show_web_page_menu(
        &mut self,
        tab: TabId,
        menu: u64,
        slot: Rect,
        at: (f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let shown = self
            .state()
            .shown_peek(self.window_id().as_str())
            .is_some_and(|peek| peek.tab_id == tab)
            || self.visible_tabs().iter().any(|shown| shown.id == tab);
        if !shown {
            return false;
        }
        let scale = f64::from(window.scale_factor());
        let position = point(
            gpui::px(((slot.x + at.0) / scale) as f32),
            gpui::px(((slot.y + at.1) / scale) as f32),
        );
        self.handle(
            Msg::Menu(Some((MenuTarget::WebPage { tab, menu }, position))),
            window,
            cx,
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(y: f64) -> PageSuggestions {
        PageSuggestions {
            tab: TabId::new("t"),
            slot: Rect::new(300.0, 60.0, 1200.0, 900.0),
            field: Rect::new(40.0, y, 180.0, 30.0),
            rows: Vec::new(),
            selected: None,
        }
    }

    #[test]
    fn the_list_sits_under_its_field_at_any_display_scale() {
        let at = placement(&shown(100.0), 1.5, 80.0, 640.0);
        assert_eq!((at.x, at.y), (240.0, 174.0));
        assert_eq!(at.width, MIN_WIDTH);
        assert!(!at.above);
    }

    #[test]
    fn the_list_moves_above_a_field_at_the_bottom_of_the_window() {
        let at = placement(&shown(520.0), 1.0, 80.0, 640.0);
        assert!(at.above);
        assert_eq!(at.y, 576.0);
    }
}
