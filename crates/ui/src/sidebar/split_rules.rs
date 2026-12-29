use std::rc::Rc;

use gpui::{
    AnyElement, FontWeight, Hsla, IntoElement, ParentElement, SharedString, Styled, div, prelude::*,
};
use state::{Action, TabId};

use crate::look::Palette;
use crate::msg::Msg;
use crate::primitives::fade_label::fade_label;
use crate::primitives::favicon::{Favicon, render_favicon};
use crate::scale::px;
use crate::sidebar::drag;
use crate::sidebar::tab_row::{
    PANE_CLOSE_INSET, PANE_GAP, PANE_ICON, PANE_INSET, PANE_LABEL_GAP, PANE_LEADING,
    pane_title_size, split_pane_shape,
};
use crate::window::chrome::{Chrome, tab_title};

pub fn pane_close_msg(tab: &TabId, pull_out: bool, empty: bool) -> Msg {
    if pull_out {
        return Msg::Store(Action::RemoveFromSplit { tab: tab.clone() });
    }
    if empty {
        telemetry::counts::count("split_empty_pane_close_clicks");
        return Msg::Store(Action::RemoveEmptySplitPane { tab: tab.clone() });
    }
    Msg::PressTabClose(tab.clone())
}

#[derive(Clone)]
pub struct GhostPane {
    pub title: SharedString,
    pub favicon: Favicon,
    pub fill: Hsla,
}

#[derive(Clone)]
pub struct GhostPanes {
    pub panes: Rc<Vec<GhostPane>>,
    pub icon: f32,
    pub title_size: f32,
}

pub fn ghost_panes(c: &Chrome, ids: &[TabId]) -> drag::GhostArt {
    let tones = drag::split_pane_tones(c, true);
    let panes = ids
        .iter()
        .filter_map(|id| c.state.tab(id.as_str()))
        .map(|tab| GhostPane {
            title: tab_title(tab),
            favicon: c.favicon(tab),
            fill: if c.is_active(&tab.id) {
                tones.selected
            } else {
                tones.rest
            },
        })
        .collect();
    drag::GhostArt::Panes(GhostPanes {
        panes: Rc::new(panes),
        icon: c.look.icon_points(PANE_ICON),
        title_size: c.points(pane_title_size()),
    })
}

pub fn ghost_pane_chips(panes: &GhostPanes, ink: Hsla, p: &Palette) -> AnyElement {
    let shape = split_pane_shape();
    div()
        .debug_selector(|| "drag-ghost-panes".into())
        .size_full()
        .px(px(PANE_INSET))
        .flex()
        .items_center()
        .gap(px(PANE_GAP))
        .children(panes.panes.iter().map(|pane| {
            div()
                .flex_1()
                .min_w_0()
                .h(px(shape.height))
                .rounded(px(shape.corner))
                .bg(pane.fill)
                .pl(px(PANE_LEADING))
                .pr(px(PANE_CLOSE_INSET))
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_none()
                        .mr(px(PANE_LABEL_GAP))
                        .child(render_favicon(&pane.favicon, panes.icon, p)),
                )
                .child(
                    div().flex_1().min_w_0().flex().items_center().child(
                        fade_label(pane.title.clone(), ink, panes.title_size)
                            .weight(FontWeight::NORMAL),
                    ),
                )
        }))
        .into_any_element()
}
