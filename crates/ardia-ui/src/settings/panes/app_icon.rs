use gpui::{Div, ParentElement, Styled, div, prelude::*};

use super::APP_ICON_COLUMN;
use crate::host::AppIconChoice;
use crate::look::Palette;
use crate::primitives::icons::{Icon, icon};
use crate::primitives::tokens::{space, type_size};
use crate::scale::px;

const APP_ICON_CHECK: f32 = 12.0;
const APP_ICON_LABEL_MAX: f32 = APP_ICON_COLUMN + space::S - APP_ICON_CHECK - space::XS;

pub(super) fn label(choice: &AppIconChoice, selected: bool, p: &Palette) -> Div {
    div()
        .relative()
        .max_w(px(APP_ICON_LABEL_MAX))
        .when(selected, |this| {
            this.child(
                div()
                    .debug_selector(|| "app-icon-check".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(gpui::relative(1.))
                    .pr(px(space::XS))
                    .flex()
                    .items_center()
                    .child(icon(Icon::CheckCircleFill, APP_ICON_CHECK, p.form_accent)),
            )
        })
        .child(
            div()
                .debug_selector(|| format!("app-icon-label:{}", choice.id))
                .text_size(px(type_size::small()))
                .text_color(if selected { p.text } else { p.text_secondary })
                .truncate()
                .child(choice.name.clone()),
        )
}
