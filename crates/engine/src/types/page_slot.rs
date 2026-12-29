use super::Rect;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PageSlot {
    pub frame: Rect,
    pub radii: [f64; 4],
}

impl From<Rect> for PageSlot {
    fn from(frame: Rect) -> Self {
        Self {
            frame,
            radii: [0.0; 4],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PageHole {
    pub frame: Rect,
    pub radius: f64,
}

impl PageHole {
    pub const fn new(frame: Rect, radius: f64) -> Self {
        Self { frame, radius }
    }

    pub fn is_valid(&self) -> bool {
        self.frame.is_valid()
            && self.frame.width > 0.0
            && self.frame.height > 0.0
            && self.radius.is_finite()
            && self.radius >= 0.0
    }
}
