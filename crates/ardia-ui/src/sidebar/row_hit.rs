use ardia_theme::layout::sidebar;
use gpui::{Edges, InteractiveElement, Pixels, Styled};

use crate::scale::px;

pub(super) fn row_height<E: InteractiveElement + Styled>(row: E) -> E {
    let half_gap = px(sidebar::row_gap() / 2.0);
    row.h(px(sidebar::row_height())).hit_outset(Edges {
        top: half_gap,
        bottom: half_gap,
        left: Pixels::ZERO,
        right: Pixels::ZERO,
    })
}
