use gpui::{Edges, Pixels};

use crate::scale::px;
use crate::sidebar::strip_layout::{GAP, PINNED_FACE_INSET, PINNED_SPACING};

pub(super) fn chip_hit_outset(left: bool, right: bool) -> Edges<Pixels> {
    let half_gap = px(GAP / 2.0);
    Edges {
        left: if left { half_gap } else { Pixels::ZERO },
        right: if right { half_gap } else { Pixels::ZERO },
        ..Default::default()
    }
}

pub(super) fn tile_hit_outset() -> Edges<Pixels> {
    let half_space = px(PINNED_SPACING / 2.0 + PINNED_FACE_INSET);
    Edges {
        left: half_space,
        right: half_space,
        ..Default::default()
    }
}
