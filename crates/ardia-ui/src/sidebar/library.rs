use std::time::Instant;

use ardia_state::model::EffectiveLayout;
use ardia_state::windows::WindowKind;
use ardia_theme::layout::sidebar;
use ardia_theme::tokens::icon_button;
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, prelude::*};

use super::pager::with_pager;
use crate::popovers::downloads;
use crate::primitives::controls::IconButton;
use crate::primitives::icons::Icon;
use crate::primitives::list::empty_state;
use crate::primitives::tokens::typography::TextRole;
use crate::scale::px;
use crate::window::chrome::Chrome;

pub(super) fn available(c: &Chrome) -> bool {
    ardia_theme::theme_look::sidebar_library()
        && c.window.kind != WindowKind::Incognito
        && c.state.effective_layout(c.window.id.as_str()) != EffectiveLayout::TopStrip
}

pub(super) fn sync(c: &Chrome, index: Option<usize>, now: Instant) -> (f32, bool) {
    let (position, animating, turned) = with_pager(c.window.id.as_str(), |pager| {
        pager.allow_library(available(c));
        pager.note_tab(c.active.map(|tab| &tab.id), now);
        let position = pager.sync(&c.window.profile_id, index, now);
        (position, pager.animating(), pager.take_library_turn())
    });
    match turned {
        Some(true) => {
            ardia_telemetry::counts::count("sidebar_library_opens");
            crate::pages::downloads::recheck_files();
        }
        Some(false) => {
            crate::pages::downloads::forget_menu_requests(crate::pages::downloads::MenuScope::Panel)
        }
        None => {}
    }
    (position, animating)
}

pub(super) fn page(c: &Chrome, position: f32) -> Option<AnyElement> {
    if position >= 0.0 || !available(c) {
        return None;
    }
    let width = c.layout.sidebar_width;
    let shown = crate::pages::downloads::shown_downloads(c.state, &c.window.id);
    let body = if shown.items.is_empty() {
        empty_state(Icon::ArrowDownCircle, "No downloads yet", None, c.p).into_any_element()
    } else {
        let key = SharedString::from(format!("library-downloads:{}", c.window.id));
        downloads::rows(c, key, &shown, downloads::FileDrag::LeavesSidebarAlone)
            .flex_1()
            .min_h_0()
            .restrict_scroll_to_axis()
            .into_any_element()
    };
    Some(
        div()
            .id("sidebar-library")
            .debug_selector(|| "sidebar-library".into())
            .absolute()
            .top(px(super::GLOW_ROOM))
            .bottom_0()
            .left(px((super::pager::LIBRARY_POSITION - position) * width))
            .w(px(width))
            .px(px(sidebar::INSET))
            .pt(px(super::sidebar_top_gap(c)))
            .flex()
            .flex_col()
            .child(heading(c))
            .child(body)
            .into_any_element(),
    )
}

fn heading(c: &Chrome) -> impl IntoElement {
    let window_id = c.window.id.clone();
    let redraw = crate::window::panes::redraw_here_keeping_parts();
    div()
        .flex_none()
        .h(px(sidebar::row_height()))
        .pl(px(sidebar::ROW_CONTENT_LEFT))
        .flex()
        .items_center()
        .child(
            TextRole::CaptionStrong
                .apply(div())
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(c.p.text_secondary)
                .child(crate::i18n::t("RECENT DOWNLOADS")),
        )
        .child(
            IconButton::new("sidebar-library-back", Icon::ChevronRight, c.p)
                .selector("sidebar-library-back")
                .size(icon_button::M)
                .tooltip("Show Tabs", c.p)
                .on_click(move |_, window, cx| {
                    with_pager(window_id.as_str(), |pager| {
                        pager.leave_library(super::motion_clock::now())
                    });
                    redraw.run(window, cx);
                    crate::window::root_wake::wake(window_id.as_str(), cx);
                }),
        )
}
