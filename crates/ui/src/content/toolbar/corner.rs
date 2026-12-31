use theme::layout::toolbar::ToolbarRow;

use super::{SplitTrailing, ToolbarPlan, trailing_layout};
use crate::window::layout::ChromeLayout;

pub(crate) fn plan_clear_of_resize_corner(
    layout: &ChromeLayout,
    row: &ToolbarRow,
    right: f32,
    card_radius: f32,
    planned: impl Fn(f32) -> ToolbarPlan,
) -> ToolbarPlan {
    let room = |gap: f32, size: f32| {
        layout.resize_corner_room(right - gap, layout.card.y + row.center - size / 2.0)
    };
    let items_room = room(
        trailing_layout(row, 1, card_radius).items_right,
        row.extension_button,
    );
    let field_room = room(
        trailing_layout(row, 0, card_radius).field_right + row.field_button_inset(),
        row.field_button,
    );
    let cleared = |room: f32| {
        let mut plan = planned(room);
        plan.trailing.items_right += room;
        plan.trailing.field_right += room;
        plan
    };
    let with_items = cleared(items_room);
    if with_items.trailing.items_width > 0.0 || field_room == items_room {
        return with_items;
    }
    let field_only = cleared(field_room);
    if field_only.trailing.items_width > 0.0 {
        with_items
    } else {
        field_only
    }
}

pub(super) fn clear_split_buttons(
    layout: &ChromeLayout,
    row: &ToolbarRow,
    right: f32,
    split: &mut SplitTrailing,
) {
    let room = layout.resize_corner_room(
        right - split.buttons_right,
        layout.card.y + row.center - row.button / 2.0,
    );
    split.buttons_right += room;
    split.field_right += room;
}
