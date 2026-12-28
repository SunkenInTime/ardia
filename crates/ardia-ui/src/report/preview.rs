use std::sync::Arc;

use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, prelude::*};

use super::state::{ReportCommand, ReportView};
use super::{format_bytes, tokens};
use crate::host::UiHost;
use crate::look::Palette;
use crate::platform_copy::REPORT_LEAVES;
use crate::primitives::controls::PushButton;
use crate::primitives::tokens::typography::TextRole;
use crate::scale::px;
use ardia_theme::tokens::space;

pub(super) fn preview(host: &Arc<dyn UiHost>, view: &ReportView, p: &Palette) -> AnyElement {
    let host = Arc::clone(host);
    div()
        .flex()
        .flex_col()
        .child(
            TextRole::Title
                .apply(div())
                .text_color(p.text)
                .child(crate::i18n::t("What's sent")),
        )
        .child(
            div()
                .mt(px(space::S))
                .text_size(px(crate::primitives::tokens::type_size::small()))
                .line_height(px(crate::primitives::tokens::line_height::body()))
                .text_color(p.text_secondary)
                .child(crate::i18n::t(REPORT_LEAVES)),
        )
        .child(
            crate::primitives::list::group_well(p)
                .id("report-preview")
                .mt(px(space::XL))
                .h(px(tokens::PREVIEW_HEIGHT))
                .overflow_y_scroll()
                .p(px(space::L))
                .child(
                    TextRole::SupportingStrong
                        .apply(div())
                        .text_color(p.text_secondary)
                        .child(crate::i18n::t("Report")),
                )
                .child(
                    div()
                        .text_size(px(crate::primitives::tokens::type_size::small()))
                        .font_family(crate::look::mono_font())
                        .text_color(p.text)
                        .child(view.payload_preview.clone().unwrap_or_else(|| "…".into())),
                )
                .child(
                    TextRole::SupportingStrong
                        .apply(div())
                        .mt(px(space::L))
                        .text_color(p.text_secondary)
                        .child(crate::i18n::t("Files")),
                )
                .map(|d| {
                    if view.files.is_empty() {
                        d.child(
                            div()
                                .text_size(px(crate::primitives::tokens::type_size::small()))
                                .text_color(p.text_secondary)
                                .child(crate::i18n::t("None")),
                        )
                    } else {
                        d.children(view.files.iter().map(|f| {
                            div()
                                .flex()
                                .gap(px(space::M))
                                .child(
                                    div()
                                        .text_size(
                                            px(crate::primitives::tokens::type_size::small()),
                                        )
                                        .font_family(crate::look::mono_font())
                                        .text_color(p.text)
                                        .child(f.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(
                                            px(crate::primitives::tokens::type_size::small()),
                                        )
                                        .text_color(p.text_secondary)
                                        .child(format_bytes(f.bytes)),
                                )
                        }))
                    }
                }),
        )
        .child(
            div().mt(px(space::XL)).flex().child(div().flex_1()).child(
                PushButton::new("report-back", "Back", p)
                    .on_click(move |_, _, _| host.report_command(ReportCommand::SetPreview(false))),
            ),
        )
        .into_any_element()
}
