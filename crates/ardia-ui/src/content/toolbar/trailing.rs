use super::{
    Bar, EXTENSION_GLYPH, PaneBadges, ToolbarAction, ToolbarPlan, Trailing, TrailingItems,
    action_button, note_press, pane_owns_incognito, trailing_layout,
};
use crate::chrome_slots::{self, SlotId};
use crate::msg::Msg;
use crate::primitives::controls::IconButton;
use crate::primitives::icons::Icon;
use crate::scale::px;
use crate::sidebar::header::window_menu;
use crate::window::chrome::Chrome;
use ardia_state::Action;
use ardia_state::docks::{DockEdge, DockOp};
use ardia_state::tabs::Tab;
use ardia_state::windows::{Popover, WindowKind};
use ardia_theme::layout::toolbar;
use gpui::{AnyElement, MouseButton, div, prelude::*};

pub(super) fn dock_panel_edges(c: &Chrome) -> Vec<DockEdge> {
    if c.window.kind == WindowKind::LittleArdia {
        return Vec::new();
    }
    let private = c.window.kind == WindowKind::Incognito;
    crate::window::dock_rails::available_edges(&c.window.docks, private)
}

pub(super) fn sidebar_dock_budget(
    row: &toolbar::ToolbarRow,
    dock_count: usize,
    casting: bool,
    actions: usize,
    menu: bool,
    room: impl Fn(f32) -> f32,
) -> (usize, bool, f32) {
    let mandatory =
        super::minimum_slots(casting, actions).max(usize::from(casting) + usize::from(menu));
    let mut room_width = room(super::items_width(
        row,
        actions + usize::from(casting) + dock_count,
    ));
    let mut slots = super::items_fitting(row, room_width);
    if slots == 0 && dock_count > 0 {
        let single_room = room(super::items_width(row, mandatory.max(1)));
        if super::items_fitting(row, single_room) > 0 {
            room_width = single_room;
            slots = super::items_fitting(row, room_width);
        }
    }
    let available = slots.saturating_sub(mandatory);
    let overflow = dock_count > available;
    let has_overflow_slot = actions > 0 || menu;
    let dock_slots = if !overflow {
        dock_count
    } else if has_overflow_slot {
        available
    } else {
        available.saturating_sub(1)
    };
    let remaining = if dock_slots > 0 {
        (room_width - super::items_width(row, dock_slots) - row.item_gap).max(0.0)
    } else {
        room_width
    };
    (dock_slots, overflow, remaining)
}

pub(super) fn slot_needed(slot: SlotId, window: &str, key: Option<&str>) -> bool {
    chrome_slots::shown_for(slot, window, key)
        || chrome_slots::inspection::inspecting(slot)
        || (slot == SlotId::ToolbarRoot
            && (chrome_slots::shown_in(SlotId::ComponentButton, window)
                || chrome_slots::inspection::inspecting(SlotId::ComponentButton)))
}

pub(super) fn leading_width(c: &Chrome, tab: Option<&Tab>) -> f32 {
    let count = chrome_slots::inline_count(
        SlotId::ToolbarLeading,
        c.window.id.as_str(),
        tab.map(|t| t.id.as_str()),
    );
    let row = toolbar::row(c.state.settings.compact_toolbar);
    count as f32 * (row.button.max(toolbar::REGULAR.extension_button) + row.item_gap)
}

impl ToolbarPlan {
    pub(super) fn reserve_leading(&mut self, requested: f32, minimum: f32) {
        self.leading_extra = requested.min((self.field_width - minimum).max(0.));
        self.field_left += self.leading_extra;
        self.field_width -= self.leading_extra;
    }

    pub(crate) fn reserve_plugins(&mut self, c: &Chrome, tab: Option<&Tab>) {
        if !chrome_slots::any() {
            return;
        }
        let window = c.window.id.as_str();
        let key = tab.map(|t| t.id.as_str());
        let row = &toolbar::themed_row(c.state.settings.compact_toolbar);
        let minimum = tab
            .map(|tab| PaneBadges::new(tab, pane_owns_incognito(c, Some(tab), true)))
            .unwrap_or_default()
            .field_min(row)
            + row.field_button;
        let leading = leading_width(c, tab);
        let inline = |slot| chrome_slots::inline_count(slot, window, key);
        if tab.is_some() {
            let mut extra = inline(SlotId::ToolbarExtensions)
                + inline(SlotId::ToolbarTrailing)
                + dock_panel_edges(c).len();
            if extra == 0
                && self.items.count() == 0
                && [SlotId::ToolbarTrailing, SlotId::ToolbarExtensions]
                    .into_iter()
                    .any(|slot| chrome_slots::shown_for(slot, window, key))
            {
                extra = 1;
            }
            self.reserve_trailing(
                row,
                c.layout.card_corners().top_right,
                minimum,
                leading,
                extra,
            );
        }
        if leading > 0. && self.field_width < minimum + leading {
            let end = self.field_left + self.field_width;
            if end >= row.button + minimum {
                self.fold_navigation(row, minimum + leading, end);
            }
        }
        self.reserve_leading(leading, minimum);
    }

    fn reserve_trailing(
        &mut self,
        row: &toolbar::ToolbarRow,
        radius: f32,
        minimum: f32,
        leading: f32,
        extra: usize,
    ) {
        if extra == 0 {
            return;
        }
        let count = self.items.count();
        let end = self.field_left + self.field_width + self.trailing.field_right;
        let full = trailing_layout(row, count + extra, radius);
        let mut single = trailing_layout(row, count + 1, radius);
        let available = end - row.button - minimum;
        let shortage = (leading + single.field_right - available).max(0.);
        let trim = shortage.min(single.items_right);
        single.items_right -= trim;
        single.field_right -= trim;
        let minimum = minimum + leading.min((available - single.field_right).max(0.));
        if end - self.field_left - single.field_right < minimum
            && self.navigation_left.is_none()
            && end >= single.field_right + minimum + row.button
        {
            self.fold_navigation(row, minimum, end - single.field_right);
        }
        let room = end - self.field_left - minimum;
        if room >= full.field_right {
            self.trailing = full;
        } else if room >= single.field_right && trim > 0. {
            self.trailing = single;
        } else if room >= single.field_right {
            let pitch = row.extension_button + row.item_gap;
            let more = ((room - single.field_right) / pitch).floor() as usize;
            self.trailing = trailing_layout(row, count + 1 + more, radius);
        } else if count == 0 && end >= minimum + row.button + single.field_right {
            self.navigation_left = Some(0.);
            self.field_left = row.button;
            self.trailing = single;
        }
        self.field_width = (end - self.field_left - self.trailing.field_right).max(0.);
    }
}

pub(super) fn leading(
    c: &Chrome,
    tab: Option<&Tab>,
    plan: &ToolbarPlan,
    controls: gpui::Div,
    navigation: impl FnOnce(gpui::Div) -> gpui::Div,
) -> gpui::Div {
    let window_id = c.window.id.as_str();
    if slot_needed(
        SlotId::ToolbarLeading,
        window_id,
        tab.map(|t| t.id.as_str()),
    ) {
        controls.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(px(plan.field_left))
                .overflow_hidden()
                .child(chrome_slots::compose(
                    SlotId::ToolbarLeading,
                    window_id,
                    tab.map(|t| t.id.as_str()),
                    || {
                        navigation(
                            div()
                                .relative()
                                .flex_none()
                                .w(px((plan.field_left - plan.leading_extra).max(0.)))
                                .h(px(toolbar::row(c.state.settings.compact_toolbar).height)),
                        )
                        .into_any_element()
                    },
                )),
        )
    } else {
        navigation(controls)
    }
}

pub(super) fn trailing(
    bar: &Bar,
    tab: &Tab,
    actions: &[ToolbarAction],
    items: TrailingItems,
    layout: Trailing,
) -> AnyElement {
    let row = bar.row;
    let window = bar.c.window.id.as_str();
    let top = px(row.center - row.extension_button / 2.0);
    let key = Some(tab.id.as_str());
    let scrolling = slot_needed(SlotId::ToolbarTrailing, window, key)
        || chrome_slots::shown_for(SlotId::ToolbarExtensions, window, key);
    let edges = dock_panel_edges(bar.c).len();
    let reserved = super::items_fitting(row, layout.items_width);
    let (items, dock_limit) = if !scrolling && edges > 0 && items.count() + edges > reserved {
        let with_overflow = if items.overflow {
            items
        } else if items.count() >= reserved && items.actions > 0 {
            TrailingItems {
                overflow: true,
                actions: items.actions - 1,
                ..items
            }
        } else {
            TrailingItems {
                overflow: true,
                ..items
            }
        };
        let dock_slots = reserved.saturating_sub(with_overflow.count()).min(edges);
        (with_overflow, Some(dock_slots))
    } else {
        (items, None)
    };
    let controls = trailing_row(bar, tab, actions, items, dock_limit, "toolbar-trailing");
    if !scrolling {
        return window_menu::guard(controls)
            .absolute()
            .right(px(layout.items_right))
            .top(top)
            .into_any_element();
    }
    div()
        .id("plugin-toolbar-scroll")
        .map(window_menu::guard)
        .debug_selector(|| "plugin-toolbar-scroll".into())
        .flex()
        .overflow_x_scroll()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .w(px(layout.items_width))
        .absolute()
        .right(px(layout.items_right))
        .top(top)
        .h(px(row.extension_button))
        .child(div().flex_none().child(chrome_slots::compose(
            SlotId::ToolbarTrailing,
            window,
            Some(tab.id.as_str()),
            || controls.into_any_element(),
        )))
        .into_any_element()
}

pub(super) fn trailing_row(
    bar: &Bar,
    tab: &Tab,
    actions: &[ToolbarAction],
    items: TrailingItems,
    dock_limit: Option<usize>,
    id: &'static str,
) -> gpui::Stateful<gpui::Div> {
    let c = bar.c;
    let row = bar.row;
    let ink = bar.ink;
    div()
        .id(id)
        .debug_selector(move || id.into())
        .h(px(row.extension_button))
        .flex()
        .items_center()
        .gap(px(row.item_gap))
        .when(items.bookmarks, |this| this.child(bookmarks_button(bar)))
        .when(items.cast, |this| {
            this.child(
                div()
                    .id("toolbar-cast-area")
                    .on_mouse_down(MouseButton::Right, {
                        let emit = c.emit.clone();
                        move |event, window, cx| {
                            cx.stop_propagation();
                            emit.send(
                                Msg::Menu(Some((
                                    crate::msg::MenuTarget::CastRoutes,
                                    event.position,
                                ))),
                                window,
                                cx,
                            );
                        }
                    })
                    .child(
                        IconButton::new("toolbar-cast", Icon::TvMedia, c.p)
                            .selector("toolbar-cast")
                            .square(row.extension_button, row.button_radius)
                            .glyph(EXTENSION_GLYPH)
                            .color(c.p.accent)
                            .fills(ink.hover, ink.pressed)
                            .toggled(
                                matches!(&c.window.chrome.popover, Some(Popover::Cast(owner, _)) if *owner == tab.id)
                                    .then_some(ink.pressed),
                            )
                            .tooltip(
                                crate::host_data::cast_routes_tooltip(
                                    &c.host.cast_routes(&c.window.id),
                                ),
                                c.p,
                            )
                            .on_click(
                                c.emit
                                    .click(Msg::Cast(crate::host::CastCommand::Show(tab.id.clone()))),
                            ),
                    ),
            )
        })
        .map(|target| {
            let append = |el| extension_actions(el, bar, tab, actions, items);
            let window = c.window.id.as_str();
            let key = Some(tab.id.as_str());
            if id == "toolbar-trailing" && slot_needed(SlotId::ToolbarExtensions, window, key) {
                target.child(chrome_slots::compose(SlotId::ToolbarExtensions, window, key, || {
                    let inner = div()
                        .id("toolbar-extension-actions")
                        .h(px(row.extension_button))
                        .flex()
                        .items_center()
                        .gap(px(row.item_gap));
                    append(inner).into_any_element()
                }))
            } else {
                append(target)
            }
        })
        .children(
            dock_panel_edges(c)
                .into_iter()
                .take(dock_limit.unwrap_or(usize::MAX))
                .map(|edge| dock_panel_button(bar, edge)),
        )
}

fn dock_panel_button(bar: &Bar, edge: DockEdge) -> AnyElement {
    let c = bar.c;
    let row = bar.row;
    let ink = bar.ink;
    let open = !c.window.docks.rail(edge).collapsed;
    let private = c.window.kind == WindowKind::Incognito;
    let title = crate::window::dock_rails::primary_panel_title(&c.window.docks, edge, private);
    let label = match (open, title) {
        (true, Some(name)) => format!("Hide {name}"),
        (false, Some(name)) => format!("Show {name}"),
        (true, None) => "Hide Side Panel".to_owned(),
        (false, None) => "Show Side Panel".to_owned(),
    };
    let tip = crate::content::find_bar::with_shortcut(
        &label,
        crate::keybindings::hint(c.state, "toggleSidePanel"),
    );
    let icon = match edge {
        DockEdge::Left => Icon::SidebarLeft,
        DockEdge::Right | DockEdge::Top | DockEdge::Bottom => Icon::SidebarRight,
    };
    let id = format!("toolbar-dock-panel-{}", edge.as_str());
    let window = c.window.id.clone();
    IconButton::new(id.clone(), icon, c.p)
        .selector(id)
        .square(row.extension_button, row.button_radius)
        .glyph(EXTENSION_GLYPH)
        .color(if open { c.p.accent } else { ink.icon })
        .fills(ink.hover, ink.pressed)
        .toggled(open.then_some(ink.pressed))
        .tooltip(tip, c.p)
        .label(label)
        .on_click(c.emit.click(Msg::Store(Action::Dock {
            window,
            op: DockOp::Toggle { edge },
        })))
        .into_any_element()
}

fn bookmarks_button(bar: &Bar) -> AnyElement {
    let c = bar.c;
    let row = bar.row;
    let ink = bar.ink;
    let emit = c.emit.clone();
    IconButton::new("toolbar-bookmarks", Icon::Bookmark, c.p)
        .selector("toolbar-bookmarks")
        .square(row.extension_button, row.button_radius)
        .glyph(EXTENSION_GLYPH)
        .color(ink.icon)
        .fills(ink.hover, ink.pressed)
        .tooltip(
            crate::content::find_bar::with_shortcut(
                "Bookmarks",
                crate::keybindings::hint(c.state, "manageBookmarks"),
            ),
            c.p,
        )
        .on_click(move |_, window, cx| {
            ardia_telemetry::counts::count("empty_tab_toolbar_bookmarks_opens");
            emit.send(Msg::command("manageBookmarks"), window, cx);
        })
        .into_any_element()
}

fn extension_actions(
    target: gpui::Stateful<gpui::Div>,
    bar: &Bar,
    tab: &Tab,
    actions: &[ToolbarAction],
    items: TrailingItems,
) -> gpui::Stateful<gpui::Div> {
    let c = bar.c;
    let row = bar.row;
    target
        .children({
            let shown = items.actions.min(actions.len());
            let reorderable = !c.window.profile_id.is_incognito() && shown > 1;
            actions
                .iter()
                .take(items.actions)
                .enumerate()
                .map(move |(index, action)| {
                    action_button(bar, &tab.id, action, (index, shown), reorderable)
                })
        })
        .on_drop({
            let emit = c.emit.clone();
            let pitch = row.extension_button + row.item_gap;
            let shown = items.actions.min(actions.len());
            move |_: &crate::content::toolbar_extensions::ExtensionDrag, window, cx| {
                if let Some((id, from, dx)) = crate::content::toolbar_extensions::drag_ended()
                    && let Some(to) =
                        crate::content::toolbar_extensions::drop_target(from, dx, pitch, shown)
                {
                    ardia_telemetry::counts::count("toolbar_extension_moves");
                    emit.send(Msg::MoveExtension { extension: id, to }, window, cx);
                }
                window.refresh();
            }
        })
        .on_mouse_up_out(MouseButton::Left, |_, window, _| {
            if crate::content::toolbar_extensions::drag_ended().is_some() {
                window.refresh();
            }
        })
        .when(items.overflow, |this| {
            this.child(extensions_menu_button(bar, &tab.id))
        })
}

fn extensions_menu_button(bar: &Bar, tab: &ardia_state::TabId) -> AnyElement {
    let c = bar.c;
    let row = bar.row;
    let ink = bar.ink;
    let id = "toolbar-extensions";
    let trigger = crate::window::hover_hold::ToolbarPopoverTrigger::new(c, tab, id);
    let measured = trigger.clone();
    let emit = c.emit.clone();
    let pressed = bar.pressed;
    let window_id = c.window.id.clone();
    let tab = tab.clone();
    div()
        .flex_none()
        .on_children_prepainted(move |children, window, _| {
            if let Some(bounds) = children.first() {
                measured.measure(*bounds, window);
            }
        })
        .child(
            IconButton::new(id, Icon::PuzzleExtension, c.p)
                .observed_control(crate::press_telemetry::dead_click::EXTENSIONS)
                .selector(id)
                .square(row.extension_button, row.button_radius)
                .glyph(EXTENSION_GLYPH)
                .color(ink.icon)
                .fills(ink.hover, ink.pressed)
                .tooltip("Extensions", c.p)
                .on_click(move |event, window, cx| {
                    note_press(pressed);
                    let button = trigger
                        .anchor(event.position())
                        .bounds(window_id.as_str(), &tab);
                    emit.send(
                        Msg::Menu(Some((
                            crate::msg::MenuTarget::ToolbarExtensions(
                                tab.clone(),
                                button.bottom_right(),
                            ),
                            event.position(),
                        ))),
                        window,
                        cx,
                    )
                }),
        )
        .into_any_element()
}

#[test]
fn narrow_toolbar_uses_outer_padding_before_clipping_a_plugin_button() {
    let row = toolbar::row(false);
    let minimum = PaneBadges::default().field_min(row) + row.field_button;
    let leading = row.button + row.item_gap;
    let single = trailing_layout(row, 1, 10.);
    let required = row.button + leading + minimum + single.field_right;
    for width in [
        160.,
        required - single.items_right,
        required,
        required + 30.,
    ] {
        let mut plan = super::plan(
            row,
            width,
            10.,
            true,
            false,
            0,
            super::NewTabTrail::default(),
        );
        plan.reserve_trailing(row, 10., minimum, leading, 28);
        plan.reserve_leading(leading, minimum);
        assert_eq!(plan.leading_extra, leading);
        assert!(plan.field_width >= minimum);
        assert!(plan.trailing.items_width >= row.extension_button);
        assert_eq!(
            plan.trailing.items_right,
            single.items_right - (required - width).max(0.)
        );
        assert_eq!(
            plan.field_left + plan.field_width + plan.trailing.field_right,
            width
        );
    }
}
