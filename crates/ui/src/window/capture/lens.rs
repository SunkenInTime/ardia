use std::time::Instant;

use super::model::CaptureRect;
use crate::content::peek_motion::PeekSpring;

pub const LENS_RESPONSE: f64 = 0.35;
const LONGEST_FRAME: f64 = 1.0 / 30.0;
const OPAQUE_SIDE: f32 = 40.0;
const SETTLED: f64 = 0.05;

#[derive(Clone, Copy, Debug)]
pub struct LensSpring {
    parts: [PeekSpring; 4],
    placed: bool,
    ticked: Option<Instant>,
}

impl Default for LensSpring {
    fn default() -> Self {
        LensSpring {
            parts: [PeekSpring::new(0.0, LENS_RESPONSE); 4],
            placed: false,
            ticked: None,
        }
    }
}

fn parts_of(rect: CaptureRect) -> [f64; 4] {
    [rect.x, rect.y, rect.w, rect.h].map(f64::from)
}

impl LensSpring {
    pub fn shown(&self) -> CaptureRect {
        let [x, y, w, h] = self.parts.map(|part| part.value as f32);
        CaptureRect {
            x,
            y,
            w: w.max(0.0),
            h: h.max(0.0),
        }
    }

    pub fn opacity(&self) -> f32 {
        let shown = self.shown();
        ((shown.w + shown.h) / 2.0 / OPAQUE_SIDE).clamp(0.0, 1.0)
    }

    pub fn placed(&self) -> bool {
        self.placed
    }

    pub fn jump(&mut self, to: CaptureRect) {
        for (part, value) in self.parts.iter_mut().zip(parts_of(to)) {
            part.jump(value);
        }
        self.placed = true;
        self.ticked = None;
    }

    pub fn aim(&mut self, to: CaptureRect, now: Instant) {
        for (part, value) in self.parts.iter_mut().zip(parts_of(to)) {
            part.aim(value, None);
        }
        self.placed = true;
        self.ticked.get_or_insert(now);
    }

    pub fn settled(&self) -> bool {
        self.parts.iter().all(|part| part.settled(SETTLED))
    }

    pub fn advance(&mut self, now: Instant) -> bool {
        if self.settled() {
            self.land();
            return false;
        }
        let since = self
            .ticked
            .map_or(LONGEST_FRAME, |then| {
                now.saturating_duration_since(then).as_secs_f64()
            })
            .min(LONGEST_FRAME);
        self.ticked = Some(now);
        for part in &mut self.parts {
            part.step(since);
        }
        if self.settled() {
            self.land();
            return false;
        }
        true
    }

    fn land(&mut self) {
        for part in &mut self.parts {
            part.jump(part.target);
        }
        self.ticked = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> CaptureRect {
        CaptureRect { x, y, w, h }
    }

    #[test]
    fn the_lens_flows_to_its_target_without_overshooting() {
        let start = Instant::now();
        let mut spring = LensSpring::default();
        spring.jump(CaptureRect::at((50.0, 50.0)));
        assert_eq!(spring.opacity(), 0.0);
        let target = rect(20.0, 30.0, 200.0, 100.0);
        spring.aim(target, start);
        let mut now = start;
        let mut widest = 0.0f32;
        for _ in 0..120 {
            now += Duration::from_millis(16);
            spring.advance(now);
            widest = widest.max(spring.shown().w);
        }
        assert_eq!(spring.shown(), target);
        assert!(widest <= 200.0 + 0.01);
        assert_eq!(spring.opacity(), 1.0);
    }

    #[test]
    fn a_new_target_keeps_the_speed_it_had() {
        let start = Instant::now();
        let mut spring = LensSpring::default();
        spring.jump(rect(0.0, 0.0, 100.0, 100.0));
        spring.aim(rect(400.0, 0.0, 100.0, 100.0), start);
        spring.advance(start + Duration::from_millis(16));
        spring.advance(start + Duration::from_millis(32));
        let before = spring.shown().x;
        spring.aim(rect(800.0, 0.0, 100.0, 100.0), start);
        spring.advance(start + Duration::from_millis(48));
        assert!(spring.shown().x > before);
        assert!(spring.parts[0].velocity > 0.0);
    }
}
