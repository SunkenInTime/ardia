pub use super::shared::space::*;
use crate::dev_tokens::{TokenSlot, f32_or};

pub const S: f32 = 6.0;
pub const ML: f32 = 10.0;

pub const SCALE: [(f32, TokenSlot); 10] = [
    (XXS, TokenSlot::SpaceXxs),
    (XS, TokenSlot::SpaceXs),
    (S, TokenSlot::SpaceS),
    (M, TokenSlot::SpaceM),
    (ML, TokenSlot::SpaceMl),
    (L, TokenSlot::SpaceL),
    (XL, TokenSlot::SpaceXl),
    (XXL, TokenSlot::SpaceXxl),
    (XXXL, TokenSlot::SpaceXxxl),
    (HUGE, TokenSlot::SpaceHuge),
];

pub fn live(value: f32) -> f32 {
    SCALE
        .iter()
        .find(|(step, _)| *step == value)
        .map_or(value, |(step, slot)| f32_or(*slot, *step))
}
