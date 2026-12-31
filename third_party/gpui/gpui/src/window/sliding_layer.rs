use crate::{App, Bounds, Pixels, Point, SceneSnapshot, Window, point, px};
use scheduler::Instant;
use std::{sync::Arc, time::Duration};

#[cfg(test)]
mod tests;

const KEYFRAMES_PER_SECOND: f32 = 960.;
const LONGEST_SETTLE: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq)]
pub struct LayerSettle {
    pub begin_time: Instant,
    pub duration: Duration,
    pub keyframes: Vec<f32>,
    pub target: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LayerMotion {
    Idle(f32),
    Tracking(f32),
    Animating(Arc<LayerSettle>),
}

impl LayerMotion {
    pub fn rest(&self) -> f32 {
        match self {
            Self::Idle(offset) | Self::Tracking(offset) => *offset,
            Self::Animating(settle) => settle.target,
        }
    }

    pub fn animation(&self, now: Instant) -> Option<&LayerSettle> {
        match self {
            Self::Animating(settle) if now < settle.begin_time + settle.duration => Some(settle),
            _ => None,
        }
    }

    pub fn offset(&self, now: Instant) -> f32 {
        let Some(settle) = self.animation(now) else {
            return self.rest();
        };
        let elapsed = now.saturating_duration_since(settle.begin_time);
        let steps = settle.keyframes.len().saturating_sub(1) as f32;
        let at = elapsed.as_secs_f32() / settle.duration.as_secs_f32() * steps;
        match settle.keyframes.get(at as usize..) {
            Some([from, to, ..]) => from + (to - from) * at.fract(),
            _ => settle.target,
        }
    }
}

pub struct SlidingLayer {
    pub key: u64,
    pub motion: LayerMotion,
}

impl SlidingLayer {
    pub fn track(&mut self, by: Pixels, now: Instant) {
        self.motion = LayerMotion::Tracking(self.motion.offset(now) + f32::from(by));
    }

    pub fn cancel(&mut self, now: Instant) {
        self.motion = LayerMotion::Idle(self.motion.offset(now));
    }

    pub fn settle(
        &mut self,
        target: Pixels,
        duration: Duration,
        now: Instant,
        curve: impl Fn(Duration) -> Pixels,
    ) {
        let (from, target) = (self.motion.offset(now), f32::from(target));
        let duration = duration.min(LONGEST_SETTLE);
        let steps = ((duration.as_secs_f32() * KEYFRAMES_PER_SECOND).ceil() as u32).max(1);
        let sample = |step: u32| f32::from(curve(duration * step / steps));
        let (lead, tail) = (from - sample(0), target - sample(steps));
        let pinned = |step: u32| {
            let part = step as f32 / steps as f32;
            sample(step) + lead * (1. - part) + tail * part
        };
        let keyframes = (0..=steps).map(pinned).collect::<Vec<_>>();
        if !keyframes.iter().all(|offset| offset.is_finite()) {
            return self.cancel(now);
        }
        self.motion = LayerMotion::Animating(Arc::new(LayerSettle {
            begin_time: now,
            duration,
            keyframes,
            target,
        }));
    }
}

pub(super) fn motion_now(cx: &App) -> Instant {
    let stepped = crate::STEPPED_ANIMATION_CLOCK.get();
    stepped.map_or_else(
        || cx.background_executor().now(),
        |(base, ahead)| base + ahead,
    )
}

impl Window {
    pub fn supports_layer_motion(&self) -> bool {
        self.platform_window.supports_layer_motion()
    }

    pub fn plays_sliding_layer(&self, key: u64) -> bool {
        let motion = self.sliding_layers.get(&key).map(|(_, motion)| motion);
        matches!(motion, Some(LayerMotion::Animating(_)))
            && self.platform_window.moves_layer(key, None)
    }

    pub fn move_sliding_layer(&mut self, layer: &SlidingLayer) -> bool {
        if let Some((_, motion)) = self.sliding_layers.get_mut(&layer.key) {
            *motion = layer.motion.clone();
        }
        self.platform_window
            .moves_layer(layer.key, Some(&layer.motion))
    }

    pub fn paint_sliding_layer(
        &mut self,
        layer: &SlidingLayer,
        snapshot: &SceneSnapshot,
        moved: Point<Pixels>,
        clip: Bounds<Pixels>,
        cx: &App,
    ) {
        self.invalidator.debug_assert_paint();
        let now = motion_now(cx);
        let offset = px(layer.motion.offset(now));
        let scale = self.scale_factor();
        let rest = moved.scale(scale);
        let window = Bounds::new(Point::default(), self.viewport_size());
        let clip = clip.intersect(&window);
        let slide = snapshot.slide(layer.key, rest, clip.scale(scale), offset.scale(scale));
        let widest = window.size.width.scale(scale);
        if self.supports_layer_motion()
            && self.fast_layers.painting.is_none()
            && let Some(slide) = slide.filter(|slide| slide.page.size.width <= widest)
            && let rows = snapshot.glass_rows(rest, slide.clip)
            && !self.next_frame.scene.paints_beneath_slide(rows)
            && self.next_frame.scene.try_push_sliding_layer(slide)
        {
            let shown = (self.current_view(), layer.motion.clone());
            self.sliding_layers.insert(layer.key, shown);
            self.move_sliding_layer(layer);
            let rest = point(rest.x - slide.page.origin.x, rest.y);
            let scene = &mut self.next_frame.scene;
            scene.replay_snapshot_translated(snapshot, rest, slide.texture());
            scene.pop_group();
        } else {
            if layer.motion.animation(now).is_some() {
                self.request_animation_frame();
            }
            self.replay_scene_snapshot_translated(snapshot, moved + point(offset, px(0.)), clip);
        }
    }

    pub(super) fn advance_sliding_layers(&mut self, now: Instant) {
        if self.sliding_layers.is_empty() {
            return;
        }
        let scale = self.scale_factor();
        let mut shown = Vec::new();
        self.rendered_frame.scene.place_slides(&mut |slide| {
            if let Some((_, motion)) = self.sliding_layers.get(&slide.key) {
                slide.offset = px(motion.offset(now)).scale(scale);
                shown.push(slide.key);
            }
        });
        self.sliding_layers.retain(|key, (_, motion)| {
            if motion.animation(now).is_none() {
                *motion = LayerMotion::Idle(motion.rest());
            }
            shown.contains(key)
        });
    }

    pub(super) fn resume_sliding_layers(&self) {
        for (key, (view, motion)) in &self.sliding_layers {
            if matches!(motion, LayerMotion::Animating(_))
                && !self.platform_window.moves_layer(*key, None)
            {
                let view = *view;
                self.on_next_frame(move |_, cx| cx.notify(view));
            }
        }
    }
}
