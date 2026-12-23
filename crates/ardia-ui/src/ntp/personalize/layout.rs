use ardia_state::Action;
use ardia_state::model::{SidebarSide, TabLayout};
use ardia_state::settings::SettingsPatch;
use ardia_theme::tokens::{capsule, concentric, radius};
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, prelude::*};

use super::{INSET, PANEL_PAD, PersonalizeCorner};
use crate::look::Palette;
use crate::msg::Msg;
use crate::primitives::a11y::Accessible;
use crate::primitives::controls::{RadioLook, Segmented, radio};
use crate::primitives::tokens::space;
use crate::primitives::tokens::typography::TextRole;
use crate::scale::px;

const LAYOUT_COLUMN: f32 = 208.0;
const LAYOUT_PREVIEW: f32 = 64.0;
const SIDE: &str = "Sidebar on the";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Arrangement {
    SideBySide,
    Stacked,
}

impl Arrangement {
    pub(super) fn for_page(width: f32) -> Self {
        if width >= Arrangement::SideBySide.panel_width() + INSET * 2. {
            Arrangement::SideBySide
        } else {
            Arrangement::Stacked
        }
    }

    pub(super) fn panel_width(self) -> f32 {
        let content = match self {
            Arrangement::SideBySide => crate::theme_editor::PAD + PANEL_PAD + LAYOUT_COLUMN,
            Arrangement::Stacked => crate::theme_editor::PAD,
        };
        content + PANEL_PAD * 2.
    }

    pub(super) fn side_by_side(self) -> bool {
        self == Arrangement::SideBySide
    }
}

fn mini_window(
    kind: TabLayout,
    side: SidebarSide,
    arrangement: Arrangement,
    p: &Palette,
) -> AnyElement {
    let bar_height = 4.;
    let frame_border = 1.;
    let bars = [1.0_f32, 0.8, 0.9];
    let rail = div()
        .flex_none()
        .w(px(22.))
        .h_full()
        .flex()
        .flex_col()
        .gap(px(space::XS))
        .children(bars.map(|share| {
            div()
                .h(px(bar_height))
                .w(gpui::relative(share))
                .rounded(px(capsule(bar_height)))
                .bg(p.progress_track)
        }));
    let strip = div()
        .flex_none()
        .w_full()
        .flex()
        .gap(px(space::XS))
        .children(bars.map(|share| {
            div()
                .h(px(bar_height))
                .w(px(24. * share))
                .rounded(px(capsule(bar_height)))
                .bg(p.progress_track)
        }));
    let page = div()
        .flex_1()
        .rounded(px(concentric(radius::control(), space::XS + frame_border)))
        .border(px(0.5))
        .border_color(p.hairline)
        .bg(p.group_fill);
    let body = div().flex_1().p(px(space::XS)).flex().gap(px(space::XS));
    let body = match (kind, side) {
        (TabLayout::Top, _) => body.flex_col().child(strip).child(page),
        (TabLayout::Sidebar, SidebarSide::Right) => body.child(page).child(rail),
        (TabLayout::Sidebar, _) => body.child(rail).child(page),
    };
    div()
        .min_h(px(LAYOUT_PREVIEW))
        .when(arrangement.side_by_side(), |this| this.flex_1())
        .flex()
        .rounded(px(radius::control()))
        .overflow_hidden()
        .border(px(frame_border))
        .border_color(p.hairline)
        .bg(p.group_fill)
        .child(body)
        .into_any_element()
}

fn layout_card(corner: &PersonalizeCorner, kind: TabLayout) -> AnyElement {
    let (id, title, subtitle) = match kind {
        TabLayout::Sidebar => (
            "personalize-layout-sidebar",
            "Sidebar",
            "Tabs down the side",
        ),
        TabLayout::Top => ("personalize-layout-top", "Classic", "Tabs along the top"),
    };
    let p = &corner.p;
    let selected = corner.layout == kind;
    let emit = corner.emit.clone();
    crate::primitives::controls::PushButton::card_tile(id, title, selected, p)
        .debug_selector(move || id.into())
        .flex_1()
        .min_w_0()
        .gap(px(space::ML))
        .flex()
        .flex_col()
        .on_click(move |_, w, cx| {
            if !selected {
                emit.send(
                    Msg::Store(Action::SetTabLayout {
                        window: None,
                        layout: kind,
                    }),
                    w,
                    cx,
                );
            }
        })
        .child(mini_window(kind, corner.side, corner.arrangement, p))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(space::XXS))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(space::M))
                        .child(radio(selected, RadioLook::Form, p))
                        .child(
                            TextRole::SupportingEmphasis
                                .apply(div())
                                .text_color(p.text)
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .text_size(px(crate::primitives::tokens::type_size::caption()))
                        .text_color(p.text_secondary)
                        .child(subtitle),
                ),
        )
        .into_any_element()
}

pub(super) fn tab_position(corner: &PersonalizeCorner) -> AnyElement {
    let p = &corner.p;
    let side_on = corner.layout == TabLayout::Sidebar;
    let side_emit = corner.emit.clone();
    let side_by_side = corner.arrangement.side_by_side();
    div()
        .when(side_by_side, |this| this.flex_1().min_w_0())
        .flex()
        .flex_col()
        .gap(px(space::ML))
        .child(
            div()
                .id("personalize-tab-layout")
                .a11y(crate::primitives::a11y::Role::RadioGroup, "Tab layout")
                .flex()
                .when(side_by_side, |this| this.flex_1().flex_col())
                .gap(px(space::ML))
                .child(layout_card(corner, TabLayout::Sidebar))
                .child(layout_card(corner, TabLayout::Top)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .when(!side_on, |this| {
                            this.opacity(ardia_theme::tokens::opacity::DIMMED)
                        })
                        .text_size(px(crate::primitives::tokens::type_size::small()))
                        .text_color(p.text_secondary)
                        .child(SIDE),
                )
                .child(
                    Segmented::new(
                        "personalize-side",
                        usize::from(corner.side == SidebarSide::Right),
                        p,
                    )
                    .label(SIDE)
                    .selector("personalize-side")
                    .disabled(!side_on)
                    .option("Left", None)
                    .option("Right", None)
                    .on_select(move |index, window, cx| {
                        if !side_on {
                            return;
                        }
                        let side = if index == 1 { "right" } else { "left" };
                        side_emit.send(
                            Msg::Store(Action::UpdateSettings {
                                patch: SettingsPatch::new().set("sidebarSide", side),
                                from_sync: false,
                            }),
                            window,
                            cx,
                        );
                    }),
                ),
        )
        .into_any_element()
}
