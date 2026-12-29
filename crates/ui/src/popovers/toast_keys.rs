use gpui::{AnyElement, IntoElement, ParentElement, Styled, div};

use crate::popovers::toast::{CAPSULE_CHAR_WIDTH, capsule_chars};
use crate::primitives::tokens::{space, toast_layout};
use crate::scale::px;

pub(crate) fn keycap_chars(keys: &str) -> usize {
    let cap = crate::primitives::controls::KEY_CAP_MIN_WIDTH
        .max(keys.chars().count() as f32 * CAPSULE_CHAR_WIDTH);
    ((cap + toast_layout::CAPSULE_GAP) / CAPSULE_CHAR_WIDTH).ceil() as usize
}

pub(crate) fn title_beside_keys(
    title: String,
    keys: Option<&str>,
    keycap: &mut Option<AnyElement>,
    room: f32,
) -> (AnyElement, bool) {
    let stacked = keys.is_some_and(|keys| {
        title.chars().count().div_ceil(2) + keycap_chars(keys) > capsule_chars(Some(room))
    });
    if !stacked {
        return (title.into_any_element(), false);
    }
    let title = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(space::XXS))
        .child(title)
        .children(keycap.take())
        .into_any_element();
    (title, true)
}
