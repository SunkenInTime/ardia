use profile::WindowFrameMark;
use telemetry::consent::Consent;

pub(crate) struct SlideFrames {
    start: WindowFrameMark,
    consent: Option<Consent>,
}

impl SlideFrames {
    pub(crate) fn start(window: u64) -> Self {
        Self {
            start: profile::window_frame_mark(window),
            consent: telemetry::counts::consent_in_scope(),
        }
    }

    pub(crate) fn finish(self) {
        let Some(slide) = profile::window_frames_since(self.start) else {
            return;
        };
        let consent = self.consent.as_ref();
        telemetry::counts::add_for(consent, "sidebar_slide_frames", slide.frames);
        telemetry::counts::add_for(consent, "sidebar_slide_late_frames", slide.late);
        telemetry::counts::add_for(consent, "sidebar_slide_dropped_frames", slide.dropped);
    }
}

pub(crate) fn begin(slot: &mut Option<SlideFrames>, window: u64) {
    if let Some(unfinished) = slot.replace(SlideFrames::start(window)) {
        unfinished.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use profile::{FrameSlot, PresentedFrame, WindowFrames};
    use std::time::{Duration, Instant};

    fn draw(window: &mut WindowFrames, count: u64) {
        let start = Instant::now();
        for index in 0..count {
            let at = start + Duration::from_millis(17 * index);
            window.presented(&PresentedFrame {
                draw_start: at,
                layout_start: at,
                layout: Duration::from_millis(1),
                prepaint: Duration::from_millis(1),
                paint: Duration::from_millis(1),
                draw_end: at + Duration::from_millis(3),
                submitted_at: at + Duration::from_millis(4),
                target_presented_at: None,
            });
        }
    }

    #[test]
    fn a_slide_counts_only_its_own_window_and_a_reversal_reports_each_slide_once() {
        let sharing = crate::tests::sharing::on("slide-frames");
        let (sliding_id, other_id) = (7_301, 7_302);
        let mut sliding = WindowFrames::new(FrameSlot::Main, sliding_id);
        let mut other = WindowFrames::new(FrameSlot::Main, other_id);
        draw(&mut sliding, 1);
        let mut slide = None;
        begin(&mut slide, sliding_id);
        draw(&mut sliding, 4);
        draw(&mut other, 9);
        begin(&mut slide, sliding_id);
        draw(&mut sliding, 3);
        draw(&mut other, 9);
        slide.take().expect("the reversed slide").finish();
        assert_eq!(sharing.taken("sidebar_slide_frames"), 7);
    }

    #[test]
    fn a_slide_that_started_before_sharing_changed_keeps_its_own_period() {
        let window_id = 7_303;
        let mut window = WindowFrames::new(FrameSlot::Main, window_id);
        draw(&mut window, 1);
        let mut slide = None;
        {
            let _off = telemetry::scope::isolated();
            begin(&mut slide, window_id);
        }
        let sharing = crate::tests::sharing::on("slide-frames-period");
        draw(&mut window, 5);
        begin(&mut slide, window_id);
        draw(&mut window, 2);
        slide.take().expect("the second slide").finish();
        assert_eq!(sharing.taken("sidebar_slide_frames"), 2);
    }
}
