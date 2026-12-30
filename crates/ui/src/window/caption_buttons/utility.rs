use gpui::AnyElement;
use state::shortcuts::Platform;

use super::{
    CloseWith, Control, LIGHT_METRICS, Metrics, Sides, WindowFrame, caption_button,
    caption_metrics_of, lights, platform, sides,
};
use crate::look::Palette;

pub struct UtilityButtons {
    sides: Sides,
    first: [f32; 2],
    metrics: Metrics,
}

pub fn caption_buttons(
    first_light: [f32; 2],
    maximized: bool,
    frame: WindowFrame,
) -> UtilityButtons {
    let platform = platform();
    let mut sides = sides(platform, maximized, frame);
    let traffic_lights = lights(&sides.trailing);
    if platform == Platform::Windows || traffic_lights {
        sides.leading = std::mem::take(&mut sides.trailing);
    }
    let metrics = if traffic_lights {
        LIGHT_METRICS
    } else {
        caption_metrics_of(platform)
    };
    UtilityButtons {
        sides,
        first: [first_light[0] - metrics.lead, first_light[1]],
        metrics,
    }
}

impl UtilityButtons {
    fn room(&self, row: &[Control]) -> f32 {
        if row.is_empty() {
            return 0.0;
        }
        self.first[0] + (row.len() - 1) as f32 * self.metrics.pitch + self.metrics.button / 2.0
    }

    pub fn leading(&self) -> f32 {
        self.room(&self.sides.leading)
    }

    pub fn trailing(&self) -> f32 {
        self.room(&self.sides.trailing)
    }

    pub fn draw(self, width: f32, p: &Palette, close: CloseWith) -> Vec<AnyElement> {
        let m = self.metrics;
        let right = width - self.trailing() + m.button / 2.0;
        let mut buttons = Vec::with_capacity(self.sides.leading.len() + self.sides.trailing.len());
        for (start, row) in [
            (self.first[0], self.sides.leading),
            (right, self.sides.trailing),
        ] {
            for (index, control) in row.into_iter().enumerate() {
                let center = [start + index as f32 * m.pitch, self.first[1]];
                let close = std::rc::Rc::clone(&close);
                buttons.push(caption_button(control, center, p, close));
            }
        }
        buttons
    }
}
