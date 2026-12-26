use std::sync::Arc;

use ardia_state::docks::{DockEdge, DockOp, Docks};
use ardia_state::{Action, WindowId};
use gpui::{
    AnyElement, App, Context, DragMoveEvent, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, prelude::*,
};

use crate::UiHost;
use crate::chrome_slots::{self, DockPanel, SlotId};
use crate::look::Palette;
use crate::primitives::controls::CloseButton;
use crate::primitives::plugin_surface;
use crate::primitives::tokens::space;
use crate::scale::px;
use crate::window::layout::{ChromeLayout, Rect};
use crate::window::place_at::PlaceAt;

pub const HEADER: f32 = 28.0;
pub const SPLITTER: f32 = 6.0;

#[derive(Clone)]
pub struct RailPlan {
    pub edge: DockEdge,
    pub rect: Option<Rect>,
    pub panels: Vec<DockPanel>,
    pub handles: Vec<u64>,
    pub active: usize,
}

impl RailPlan {
    pub fn lit(&self, highlighted: Option<u64>) -> Option<u64> {
        highlighted.filter(|handle| self.handles.contains(handle))
    }
}

pub fn available_edges(docks: &Docks, private: bool) -> Vec<DockEdge> {
    let any_entries = DockEdge::ALL
        .into_iter()
        .any(|edge| chrome_slots::contributed_in(SlotId::dock(edge), private));
    if !chrome_slots::has_dock_panels() && !any_entries {
        return Vec::new();
    }
    let shown = chrome_slots::shown_dock_handles_in(docks, private);
    DockEdge::ALL
        .into_iter()
        .filter(|&edge| {
            let slot = SlotId::dock(edge);
            !chrome_slots::muted(slot)
                && (shown.iter().any(|(at, _, _)| *at == edge)
                    || chrome_slots::contributed_in(slot, private))
        })
        .collect()
}

pub fn toggle_ops(docks: &Docks, private: bool) -> Vec<DockOp> {
    let edges = available_edges(docks, private);
    if edges.is_empty() {
        return Vec::new();
    }
    let open: Vec<DockEdge> = edges
        .iter()
        .copied()
        .filter(|&edge| !docks.rail(edge).collapsed)
        .collect();
    if open.is_empty() {
        edges
            .into_iter()
            .map(|edge| DockOp::Open { edge })
            .collect()
    } else {
        open.into_iter()
            .map(|edge| DockOp::Collapse { edge })
            .collect()
    }
}

pub fn primary_panel_title(docks: &Docks, edge: DockEdge, private: bool) -> Option<SharedString> {
    let shown = chrome_slots::shown_dock_handles_in(docks, private);
    let here: Vec<&DockPanel> = shown
        .iter()
        .filter(|(at, _, _)| *at == edge)
        .map(|(_, _, panel)| panel)
        .collect();
    if here.is_empty() {
        return None;
    }
    let ids: Vec<&str> = here.iter().map(|panel| panel.id.as_ref()).collect();
    let active = docks.rail(edge).active_of(&ids);
    here.iter()
        .find(|panel| Some(panel.id.as_ref()) == active)
        .or_else(|| here.first())
        .map(|panel| panel.title.clone())
}

pub fn plan(docks: &Docks, private: bool) -> Vec<RailPlan> {
    let any_entries = DockEdge::ALL
        .into_iter()
        .any(|edge| chrome_slots::contributed_in(SlotId::dock(edge), private));
    if !chrome_slots::has_dock_panels() && !any_entries {
        return Vec::new();
    }
    let shown = chrome_slots::shown_dock_handles_in(docks, private);
    DockEdge::ALL
        .into_iter()
        .filter_map(|edge| {
            let rail = docks.rail(edge);
            let slot = SlotId::dock(edge);
            if rail.collapsed || chrome_slots::muted(slot) {
                return None;
            }
            let here: Vec<(u64, &DockPanel)> = shown
                .iter()
                .filter(|(at, _, _)| *at == edge)
                .map(|(_, handle, panel)| (*handle, panel))
                .collect();
            if here.is_empty() && !chrome_slots::contributed_in(slot, private) {
                return None;
            }
            let ids: Vec<&str> = here.iter().map(|(_, panel)| panel.id.as_ref()).collect();
            let order = rail.ordered(&ids);
            let active_id = rail.active_of(&ids);
            let (handles, panels): (Vec<u64>, Vec<DockPanel>) = order
                .iter()
                .filter_map(|id| here.iter().find(|(_, panel)| panel.id.as_ref() == *id))
                .map(|(handle, panel)| (*handle, (*panel).clone()))
                .unzip();
            let active = panels
                .iter()
                .position(|panel| Some(panel.id.as_ref()) == active_id)
                .unwrap_or(0);
            Some(RailPlan {
                edge,
                rect: None,
                panels,
                handles,
                active,
            })
        })
        .collect()
}

pub fn reserve(
    plans: &mut [RailPlan],
    docks: &Docks,
    layout: &mut ChromeLayout,
    side_room: f32,
) -> Option<Rect> {
    let mut sizes = [0.0; 4];
    for plan in plans.iter() {
        sizes[edge_slot(plan.edge)] = docks.rail(plan.edge).size_or(plan.edge) as f32;
    }
    let (rects, side) = layout.reserve_docks_and_side_panels(sizes, side_room);
    for plan in plans.iter_mut() {
        plan.rect = rects[edge_slot(plan.edge)];
    }
    side
}

fn edge_slot(edge: DockEdge) -> usize {
    DockEdge::ALL
        .iter()
        .position(|known| *known == edge)
        .unwrap_or(0)
}

#[derive(Clone, Copy)]
struct DockDrag {
    edge: DockEdge,
}

struct DragGhost;

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn dispatch(host: &Arc<dyn UiHost>, window: &WindowId, op: DockOp) {
    host.dispatch(Action::Dock {
        window: window.clone(),
        op,
    });
}

fn dragged_size(edge: DockEdge, event: &DragMoveEvent<DockDrag>) -> f32 {
    let bounds = event.bounds;
    let at = event.event.position;
    let extent = match edge {
        DockEdge::Left => at.x - bounds.left(),
        DockEdge::Right => bounds.right() - at.x,
        DockEdge::Top => at.y - bounds.top(),
        DockEdge::Bottom => bounds.bottom() - at.y,
    };
    crate::scale::points(extent)
}

fn splitter(edge: DockEdge, p: &Palette) -> AnyElement {
    let thin = px(SPLITTER);
    let base = crate::primitives::shapes::Divider::resize_handle(
        SharedString::from(format!("dock-splitter-{}", edge.as_str())),
        p,
    )
    .debug_selector(move || format!("dock-splitter-{}", edge.as_str()))
    .absolute();
    let placed = match edge {
        DockEdge::Left => base
            .top_0()
            .bottom_0()
            .right(-thin / 2.0)
            .w(thin)
            .cursor_col_resize(),
        DockEdge::Right => base
            .top_0()
            .bottom_0()
            .left(-thin / 2.0)
            .w(thin)
            .cursor_col_resize(),
        DockEdge::Top => base
            .left_0()
            .right_0()
            .bottom(-thin / 2.0)
            .h(thin)
            .cursor_row_resize(),
        DockEdge::Bottom => base
            .left_0()
            .right_0()
            .top(-thin / 2.0)
            .h(thin)
            .cursor_row_resize(),
    };
    placed
        .on_drag(DockDrag { edge }, |_, _, _, cx| cx.new(|_| DragGhost))
        .into_any_element()
}

fn header(plan: &RailPlan, host: &Arc<dyn UiHost>, window: &WindowId, p: &Palette) -> AnyElement {
    let edge = plan.edge;
    let close_host = Arc::clone(host);
    let close_window = window.clone();
    let close_id = SharedString::from(format!("dock-close-{}", edge.as_str()));
    let close_selector = close_id.clone();
    div()
        .flex_none()
        .h(px(HEADER))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(space::XXS))
        .px(px(space::S))
        .border_b(px(crate::primitives::tokens::THICK_HAIRLINE))
        .border_color(p.divider)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(space::XXS))
                .overflow_hidden()
                .children(plan.panels.iter().enumerate().map(|(index, panel)| {
                    let selected = index == plan.active;
                    let host = Arc::clone(host);
                    let window = window.clone();
                    let id = panel.id.clone();
                    let selector = format!("dock-tab-{}-{}", edge.as_str(), panel.id);
                    crate::primitives::list::ListRow::compact_tab(
                        SharedString::from(selector.clone()),
                        panel.title.clone(),
                        selected,
                        p,
                    )
                    .debug_selector(move || selector)
                    .on_click(move |_, _, _| {
                        dispatch(
                            &host,
                            &window,
                            DockOp::Activate {
                                edge,
                                panel: id.to_string(),
                            },
                        )
                    })
                })),
        )
        .child(
            div()
                .flex_none()
                .debug_selector(move || close_selector.to_string())
                .child(
                    CloseButton::new(close_id, p)
                        .tooltip("Close Side Panel")
                        .on_click(move |_, _, _| {
                            dispatch(&close_host, &close_window, DockOp::Collapse { edge });
                        }),
                ),
        )
        .into_any_element()
}

pub fn rail(
    plan: &RailPlan,
    host: &Arc<dyn UiHost>,
    window: &WindowId,
    p: &Palette,
    radius: f32,
) -> AnyElement {
    let edge = plan.edge;
    let resize_host = Arc::clone(host);
    let resize_window = window.clone();
    let body = plan.panels.get(plan.active).map(|panel| {
        plugin_surface::plugin_layer_cap(
            crate::window::overlay_layers::PLUGIN_OVERLAY_PRIORITY,
            crate::chrome_slots::Portal::new(panel.view.clone()).into_any_element(),
        )
    });
    let lit = plan.lit(crate::chrome_slots::highlighted());
    let card = plugin_surface::dock_card(
        SharedString::from(format!("dock-rail-glass-{}", edge.as_str())),
        radius,
        p,
        header(plan, host, window, p),
        body,
    );
    let element = div()
        .id(SharedString::from(format!("dock-rail-{}", edge.as_str())))
        .debug_selector(move || format!("dock-rail-{}", edge.as_str()))
        .size_full()
        .relative()
        .on_drag_move(move |event: &DragMoveEvent<DockDrag>, _, cx: &mut App| {
            let drag = *event.drag(cx);
            if drag.edge != edge {
                return;
            }
            dispatch(
                &resize_host,
                &resize_window,
                DockOp::Resize {
                    edge,
                    size: dragged_size(edge, event),
                },
            );
        })
        .child(card)
        .child(splitter(edge, p))
        .into_any_element();
    match lit {
        Some(handle) => crate::chrome_slots::outlined(handle, true, element),
        None => element,
    }
}

pub fn placed(plan: &RailPlan, element: AnyElement) -> Option<AnyElement> {
    let rect = plan.rect?;
    Some(div().place_at(rect).child(element).into_any_element())
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext, TestAppContext};

    use super::*;

    struct Blank;

    impl Render for Blank {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn hovering_a_dock_row_in_the_inspector_lights_up_its_live_rail(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let panel = DockPanel {
                id: "p.chat".into(),
                title: "Chat".into(),
                owner: "plugin:p".into(),
                view: cx.new(|_| Blank).into(),
            };
            let handle = chrome_slots::register_dock_panel(DockEdge::Right, panel, cx);
            let row = chrome_slots::dock_panels(cx)[0].id;
            assert_eq!(
                row,
                handle.id(),
                "the Inspector row carries the dock handle"
            );
            let plans = plan(&Docks::default(), false);
            let rail = plans
                .iter()
                .find(|rail| rail.edge == DockEdge::Right)
                .expect("the right rail is planned");
            assert_eq!(rail.handles, vec![row]);
            assert_eq!(rail.lit(chrome_slots::highlighted()), None);
            assert!(chrome_slots::set_highlight(Some(row), cx));
            assert_eq!(rail.lit(chrome_slots::highlighted()), Some(row));
            assert_eq!(rail.lit(Some(row + 1)), None, "other rows leave it alone");
            assert!(chrome_slots::set_highlight(None, cx));
            assert!(handle.dispose(cx));
        });
    }
}
