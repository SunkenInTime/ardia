use gpui::{App, Entity};

use super::Sheet;
use crate::primitives::text_input::TextInput;

fn is_exact(sheet: &Sheet, field: usize) -> bool {
    match sheet {
        Sheet::Address { .. } => false,
        Sheet::Engine { .. } | Sheet::SiteSearch { .. } => field > 0,
        _ => true,
    }
}

pub(super) fn keep_words(sheet: &Sheet, fields: &[Entity<TextInput>], cx: &mut App) {
    for (at, field) in fields.iter().enumerate() {
        if is_exact(sheet, at) {
            field.update(cx, |field, _| field.keep_words());
        }
    }
}
