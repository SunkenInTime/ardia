use std::time::{Duration, Instant};

use super::{LoadFrame, Stop, front_of, layer_alphas, product, stop_at};
use crate::content::load_color::LoadColors;
use crate::primitives::gradient_fill::gradient_fill;
use crate::primitives::tokens::ease::{lerp, smoothstep};
use gpui::{ParentElement, Styled, div};

pub const BLEND_START: f32 = 0.7;
pub const BLEND_FULL: f32 = 0.9;
pub const SHEEN_PERIOD: Duration = Duration::from_millis(1600);
pub const SHEEN_PASS: f32 = 0.78;
pub const SHEEN_HALF: f32 = 130.0;
pub const SHEEN_SHARE: f32 = 0.3;
pub const SHEEN_STRENGTH: f32 = 0.85;
pub const SHEEN_SAMPLES: i32 = 3;
pub const GLOW_BANDS: usize = 24;

pub fn sheen_phase(since: Instant, now: Instant) -> Option<f32> {
    let cycles = now.saturating_duration_since(since).as_secs_f32() / SHEEN_PERIOD.as_secs_f32();
    let pass = cycles.fract() / SHEEN_PASS;
    (pass < 1.0).then(|| smoothstep(pass))
}

pub fn blend_ramp(filled: f32) -> Vec<Stop> {
    if filled <= 0.0 {
        return vec![(0.0, 0.0)];
    }
    let strength = lerp(BLEND_START, BLEND_FULL, filled.min(1.0));
    vec![(0.0, strength), (filled, 0.0)]
}

pub fn sheen_band(phase: f32, filled: f32, width: f32) -> Vec<Stop> {
    let body = filled * width;
    let half = SHEEN_HALF.min(body * SHEEN_SHARE);
    let front = front_of(width).cap / 2.0;
    let centre = phase * (body + front + 2.0 * half) - half;
    (-SHEEN_SAMPLES..=SHEEN_SAMPLES)
        .map(|i| {
            let offset = i as f32 / SHEEN_SAMPLES as f32;
            let x = centre + offset * half;
            let lit = smoothstep(1.0 - (x - body) / front);
            let alpha = SHEEN_STRENGTH * smoothstep(1.0 - offset.abs()) * lit;
            (x / width, alpha)
        })
        .collect()
}

pub fn banded(glow: &[Stop]) -> Vec<Stop> {
    let (Some(first), Some(last)) = (glow.first(), glow.last()) else {
        return Vec::new();
    };
    let edge = |i: usize| lerp(first.0, last.0, i as f32 / GLOW_BANDS as f32);
    (0..GLOW_BANDS)
        .flat_map(|i| {
            let (top, bottom) = (edge(i), edge(i + 1));
            let alpha = stop_at(glow, 0.5 * (top + bottom));
            [(top, alpha), (bottom, alpha)]
        })
        .collect()
}

pub fn washes(
    frame: LoadFrame,
    colors: LoadColors,
    rows: &[Stop],
    side: &[Stop],
    width: f32,
    corner: f32,
) -> gpui::Div {
    let layer = div().absolute().inset_0();
    let (alpha, _) = layer_alphas(frame);
    if alpha <= 0.0 || width <= 0.0 {
        return layer;
    }
    let blend = colors
        .blends()
        .then(|| (colors.secondary, blend_ramp(frame.filled)));
    let sheen = frame
        .sheen
        .map(|phase| (colors.secondary, sheen_band(phase, frame.filled, width)));
    layer.children(blend.into_iter().chain(sheen).map(|(color, across)| {
        gradient_fill(color.opacity(alpha), rows)
            .fade(&product(side, &across))
            .rounded_within(0.0, width, corner)
    }))
}

#[cfg(test)]
mod tests {
    use super::super::{FINISH, HIDE, HOLD, LASTING_AFTER, LoadFill, PROGRESS};
    use super::*;

    const WIDTH: f32 = 600.0;

    fn half_pass() -> Duration {
        SHEEN_PERIOD.mul_f32(SHEEN_PASS / 2.0)
    }

    fn loading_fill(t0: Instant, still: bool) -> (LoadFill, Instant) {
        let shown = t0 + LASTING_AFTER;
        let mut fill = LoadFill::new(t0);
        fill.sync(true, 0.3, WIDTH, t0, still);
        assert_eq!(fill.frame(t0).sheen, None);
        fill.sync(true, 0.3, WIDTH, shown, still);
        (fill, shown)
    }

    #[test]
    fn the_second_colour_rises_with_progress_and_leaves_the_front_in_the_first() {
        assert!(stop_at(&blend_ramp(0.8), 0.0) > stop_at(&blend_ramp(0.2), 0.0));
        for filled in [0.1, 0.2, 0.8, 1.0] {
            let ramp = blend_ramp(filled);
            assert!((BLEND_START..=BLEND_FULL).contains(&stop_at(&ramp, 0.0)));
            assert!(stop_at(&ramp, filled / 2.0) > 0.0);
            assert_eq!(stop_at(&ramp, filled), 0.0);
            assert_eq!(stop_at(&ramp, 1.0), 0.0);
        }
        let empty = product(&[(0.0, 1.0)], &blend_ramp(0.0));
        assert!(empty.iter().all(|stop| stop.1 == 0.0), "{empty:?}");
    }

    #[test]
    fn the_sheen_crosses_the_lit_body_then_rests_before_the_next_pass() {
        let t0 = Instant::now();
        assert_eq!(sheen_phase(t0, t0), Some(0.0));
        let mid = sheen_phase(t0, t0 + half_pass()).expect("mid pass");
        assert!((mid - 0.5).abs() < 1e-3);
        assert_eq!(
            sheen_phase(t0, t0 + SHEEN_PERIOD.mul_f32((1.0 + SHEEN_PASS) / 2.0)),
            None
        );
        let next = sheen_phase(t0, t0 + SHEEN_PERIOD + half_pass());
        assert!((next.expect("next pass") - 0.5).abs() < 1e-3);

        let filled = 0.5;
        let lit = |phase: f32, at: f32| stop_at(&sheen_band(phase, filled, WIDTH), at);
        let middle = (filled + front_of(WIDTH).cap / 2.0 / WIDTH) / 2.0;
        assert!((lit(0.5, middle) - SHEEN_STRENGTH).abs() < 1e-3);
        assert!(lit(0.3, 0.1) > lit(0.7, 0.1));
        let spacing = SHEEN_HALF / SHEEN_SAMPLES as f32;
        let past = filled + (front_of(WIDTH).cap / 2.0 + spacing) / WIDTH;
        for phase in [0.0, 0.25, 0.5, 0.75, 1.0] {
            assert_eq!(lit(phase, past), 0.0, "past the front at {phase}");
        }
        for filled in [0.1, 0.3, 0.8] {
            let band = sheen_band(0.5, filled, WIDTH);
            let span = band[band.len() - 1].0 - band[0].0;
            assert!(
                span <= 0.7 * filled,
                "the sheen covers the fill at {filled}"
            );
        }
        for phase in [0.0, 1.0] {
            let shown = product(&[(0.0, 1.0)], &sheen_band(phase, filled, WIDTH));
            assert!(
                shown.iter().all(|stop| stop.1 < 1e-3),
                "a pass starts and ends dark: {shown:?}"
            );
        }
    }

    #[test]
    fn banded_rows_hold_one_alpha_each_and_follow_the_glow() {
        let rows = banded(&super::super::GLOW);
        assert_eq!(rows.len(), 2 * GLOW_BANDS);
        assert!(rows.chunks(2).all(|row| row[0].1 == row[1].1));
        assert!(rows.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        assert_eq!((rows[0].0, rows[rows.len() - 1].0), (0.0, 1.0));
        assert!(banded(&[]).is_empty());
    }

    #[test]
    fn the_sheen_runs_from_the_start_of_a_load_until_the_bar_is_gone() {
        let (mut fill, shown) = loading_fill(Instant::now(), false);
        assert_eq!(fill.frame(shown).sheen, Some(0.0));
        let mid = shown + half_pass();
        fill.sync(true, 0.6, WIDTH, mid, false);
        let moving = fill.frame(mid).sheen.expect("still sweeping");
        assert!((moving - 0.5).abs() < 1e-3, "progress restarted the sheen");

        fill.sync(false, 1.0, WIDTH, mid, false);
        assert_eq!(fill.frame(mid).sheen, Some(moving));
        assert_eq!(layer_alphas(fill.frame(mid + FINISH)).0, 0.0);

        let again = mid + FINISH / 2;
        let mut reloaded = fill.clone();
        reloaded.sync(true, 0.1, WIDTH, again, false);
        reloaded.sync(true, 0.1, WIDTH, again + LASTING_AFTER, false);
        assert_eq!(
            reloaded.frame(again + LASTING_AFTER).sheen,
            sheen_phase(shown, again + LASTING_AFTER),
            "a load that starts while the bar shows keeps its sheen moving"
        );

        let gone = mid + FINISH + HOLD + HIDE;
        fill.sync(false, 1.0, WIDTH, gone, false);
        assert_eq!(fill.frame(gone).sheen, None);
        assert!(!fill.animating(gone));
    }

    #[test]
    fn reduce_motion_drops_the_sheen_and_turning_it_off_starts_a_fresh_pass() {
        let (mut fill, shown) = loading_fill(Instant::now(), true);
        for later in [PROGRESS, half_pass(), SHEEN_PERIOD * 3] {
            fill.sync(true, 0.4, WIDTH, shown + later, true);
            assert_eq!(fill.frame(shown + later).sheen, None);
        }
        let on = shown + SHEEN_PERIOD * 4;
        fill.sync(true, 0.4, WIDTH, on, false);
        assert_eq!(fill.frame(on).sheen, Some(0.0));
        fill.sync(true, 0.4, WIDTH, on + half_pass(), true);
        assert_eq!(fill.frame(on + half_pass()).sheen, None);
    }
}
