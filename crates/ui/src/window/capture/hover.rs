use std::sync::Arc;

use gpui::{Context, KeyDownEvent, MouseMoveEvent, RenderImage, Window};

use super::blocks::{LOOKUP_TIMEOUT, Outcome};
use super::model::{CaptureRect, size_label};
use super::overlay::{LENS_PADDING, LensScene, RING};
use super::{page_point, pane_points};
use crate::window::browser_window::BrowserWindowView;
use crate::window::layout::Rect;

fn inside(pane: Rect, point: (f32, f32)) -> bool {
    let size = pane_points(pane);
    (0.0..size.0).contains(&point.0) && (0.0..size.1).contains(&point.1)
}

impl BrowserWindowView {
    pub(super) fn apply_blocks(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        if let Some(block) = outcome.copy {
            self.capture.press = None;
            let painted = self.capture.painted.as_ref().map(|painted| painted.frame);
            if let Some(frame) = painted
                && self.host.capture_block(&self.window_id, frame, block)
            {
                self.capture.ending = true;
                self.capture.lookup_timer = None;
            }
            cx.notify();
            return;
        }
        let Some(ask) = outcome.ask else {
            return;
        };
        self.host
            .capture_command(crate::host::CaptureCommand::Lookup {
                window: self.window_id.clone(),
                ask: ask.ask,
                point: ask.point,
            });
        self.capture.lookup_timer = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(LOOKUP_TIMEOUT).await;
            let _ = view.update(cx, |view, cx| {
                let pressing = view.capture.press.is_some();
                let outcome = view.capture.blocks.timed_out(ask.ask, pressing);
                view.apply_blocks(outcome, cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn follow_frame(
        &mut self,
        pane: Rect,
        frame: u64,
        ready: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let pointer = (!self.pointer_exited)
            .then(|| page_point(pane, window.mouse_position()))
            .filter(|point| inside(pane, *point));
        let viewport = (pane.x, pane.y, pane.w, pane.h);
        let outcome = self.capture.blocks.sync(viewport, frame, ready, pointer);
        self.apply_blocks(outcome, cx);
    }

    pub(super) fn place_lens(
        &mut self,
        picture: &Arc<RenderImage>,
        picture_points: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<LensScene> {
        let scale = crate::scale::current();
        let drawn = picture.size(0);
        let pixels = (drawn.width.0 as f32, drawn.height.0 as f32);
        let now = cx.background_executor().now();
        let capture = &mut self.capture;
        if let Some((drag, bounds)) = capture
            .press
            .and_then(|press| press.rect().map(|drag| (drag, press.bounds)))
        {
            capture.lens.jump(drag.grown(RING * scale));
            capture.aimed = None;
            capture.label = Some(size_label(
                drag.in_frame(bounds, picture_points),
                pixels,
                picture_points,
            ));
        } else {
            let target = capture.blocks.lens();
            if capture.aimed != Some(target) {
                capture.aimed = Some(target);
                if let Some(block) = target {
                    capture.label = Some(size_label(block, pixels, picture_points));
                }
                let pointer = capture.blocks.pointer();
                let goal = match (target, pointer) {
                    (Some(block), _) => block.grown(LENS_PADDING * scale),
                    (None, Some(point)) => CaptureRect::at(point),
                    (None, None) => CaptureRect::at(capture.lens.shown().center()),
                };
                let seed = pointer.or(target.map(|block| block.center()));
                if let Some(seed) =
                    seed.filter(|_| !capture.lens.placed() || capture.lens.opacity() <= 0.0)
                {
                    capture.lens.jump(CaptureRect::at(seed));
                }
                if cx.reduce_motion() {
                    capture.lens.jump(goal);
                } else {
                    capture.lens.aim(goal, now);
                }
            }
            if capture.lens.advance(now) {
                window.request_animation_frame();
            }
        }
        let opacity = capture.lens.opacity();
        (opacity > 0.0).then(|| LensScene {
            outer: capture.lens.shown(),
            opacity,
            label: capture.label.clone(),
        })
    }

    pub(crate) fn capture_hovered(
        &mut self,
        pane: Rect,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if self.capture.press.is_some() || event.pressed_button.is_some() {
            return;
        }
        let point = page_point(pane, event.position);
        if !inside(pane, point) {
            self.capture_left(cx);
            return;
        }
        let outlined = self.capture.blocks.outlines_blocks();
        let outcome = self.capture.blocks.hover_at(point);
        self.apply_blocks(outcome, cx);
        if outlined != self.capture.blocks.outlines_blocks() {
            cx.notify();
        }
    }

    pub(crate) fn capture_left(&mut self, cx: &mut Context<Self>) {
        if self.capture.press.is_some() {
            return;
        }
        let shown = |blocks: &super::blocks::Blocks| (blocks.lens(), blocks.outlines_blocks());
        let before = shown(&self.capture.blocks);
        self.capture.blocks.left(None);
        if shown(&self.capture.blocks) != before {
            cx.notify();
        }
    }

    pub(crate) fn capture_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let held = event.keystroke.modifiers;
        if held.platform || held.control || held.alt {
            return;
        }
        if self.capture.press.is_some() {
            return;
        }
        match event.keystroke.key.as_str() {
            "up" => {
                self.capture.blocks.step(true);
            }
            "down" => {
                self.capture.blocks.step(false);
            }
            "enter" => {
                let outcome = self.capture.blocks.confirm();
                self.apply_blocks(outcome, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
