use crate::{Bounds, ContentMask, Pixels, Point, Window, point};

#[derive(Clone, Default)]
pub(crate) struct HitboxShift {
    pub(crate) by: Point<Pixels>,
    stationary: Option<ContentMask<Pixels>>,
}

impl HitboxShift {
    pub(crate) fn clip(&self, mask: ContentMask<Pixels>) -> ContentMask<Pixels> {
        let Some(stationary) = &self.stationary else {
            return mask;
        };
        let fixed = stationary.bounds;
        let (low, high) = (mask.bounds.origin, mask.bounds.bottom_right());
        let (start, end) = (fixed.origin, fixed.bottom_right());
        let from_start = |edge: Pixels, limit: Pixels, by: Pixels| {
            if edge <= limit { limit } else { edge + by }
        };
        let from_end = |edge: Pixels, limit: Pixels, by: Pixels| {
            if edge >= limit { limit } else { edge + by }
        };
        let moved = Bounds::from_corners(
            point(
                from_start(low.x, start.x, self.by.x),
                from_start(low.y, start.y, self.by.y),
            ),
            point(
                from_end(high.x, end.x, self.by.x),
                from_end(high.y, end.y, self.by.y),
            ),
        );
        ContentMask {
            bounds: moved.intersect(&fixed),
        }
    }
}

struct ShiftScope<'a> {
    window: &'a mut Window,
    outer: HitboxShift,
}

impl Drop for ShiftScope<'_> {
    fn drop(&mut self) {
        self.window.hitbox_shift = self.outer.clone();
    }
}

impl Window {
    #[allow(missing_docs)]
    pub fn with_hitbox_shift<R>(
        &mut self,
        shift: Point<Pixels>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let outer = self.hitbox_shift.clone();
        let stationary = outer
            .stationary
            .clone()
            .unwrap_or_else(|| self.content_mask());
        self.hitbox_shift = HitboxShift {
            by: outer.by + shift,
            stationary: Some(stationary),
        };
        let scope = ShiftScope {
            window: self,
            outer,
        };
        f(&mut *scope.window)
    }
}
