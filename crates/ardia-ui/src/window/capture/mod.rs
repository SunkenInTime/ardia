pub mod blocks;
mod hover;
pub mod lens;
pub mod model;
mod overlay;

pub use model::{
    CaptureLookup, CaptureMsg, CapturePress, CaptureRect, CaptureShown, DRAG_SLOP, SMALLEST_DRAG,
};
pub use overlay::{CAPTURE_HINT, CaptureScene, LensScene, capture_block_hint_on};

use std::sync::Arc;
use std::time::Instant;

use ardia_state::TabId;
use gpui::{
    Context, FocusHandle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    RenderImage, ScrollDelta, ScrollEvent, ScrollPhase, Task, Window,
};

use crate::window::browser_window::BrowserWindowView;
use crate::window::layout::Rect;

const POINTS_PER_LINE: f32 = 100.0 / 3.0;

struct Painted {
    frame: u64,
    picture: Arc<RenderImage>,
    points: (f32, f32),
}

pub struct CaptureUi {
    focus: FocusHandle,
    press: Option<CapturePress>,
    held_focus: bool,
    ending: bool,
    refreshes: model::Refreshes,
    painted: Option<Painted>,
    blocks: blocks::Blocks,
    lens: lens::LensSpring,
    aimed: Option<Option<CaptureRect>>,
    label: Option<String>,
    lookup_timer: Option<Task<()>>,
    clock: Option<Instant>,
}

impl CaptureUi {
    pub fn new(focus: FocusHandle) -> CaptureUi {
        CaptureUi {
            focus,
            press: None,
            held_focus: false,
            ending: false,
            refreshes: model::Refreshes::default(),
            painted: None,
            blocks: blocks::Blocks::default(),
            lens: lens::LensSpring::default(),
            aimed: None,
            label: None,
            lookup_timer: None,
            clock: None,
        }
    }

    fn forget_blocks(&mut self) {
        self.blocks = self.blocks.fresh();
        self.lens = lens::LensSpring::default();
        self.aimed = None;
        self.label = None;
        self.lookup_timer = None;
    }

    pub fn focus(&self) -> &FocusHandle {
        &self.focus
    }
}

pub(crate) fn pane_points(pane: Rect) -> (f32, f32) {
    let scale = crate::scale::current();
    (pane.w * scale, pane.h * scale)
}

fn page_point(pane: Rect, position: Point<Pixels>) -> (f32, f32) {
    let scale = crate::scale::current();
    (
        f32::from(position.x) - pane.x * scale,
        f32::from(position.y) - pane.y * scale,
    )
}

fn scrolled_points(delta: ScrollDelta) -> (f32, f32) {
    match delta {
        ScrollDelta::Pixels(delta) => (-f32::from(delta.x), -f32::from(delta.y)),
        ScrollDelta::Lines(delta) => (-delta.x * POINTS_PER_LINE, -delta.y * POINTS_PER_LINE),
    }
}

impl BrowserWindowView {
    pub(crate) fn capture(&mut self, msg: CaptureMsg, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.host.capture_shown(&self.window_id);
        match msg {
            CaptureMsg::Toggle if shown.is_some() => self.end_capture(),
            CaptureMsg::Toggle => {
                if let Some(tab) = self.active_tab() {
                    self.capture.ending = false;
                    self.capture.press = None;
                    self.capture.forget_blocks();
                    self.host.start_capture(&self.window_id, &tab.id);
                }
            }
            CaptureMsg::Cancel => self.end_capture(),
        }
        let _ = window;
        cx.notify();
    }

    fn end_capture(&mut self) {
        self.capture.press = None;
        self.capture.ending = true;
        self.capture.lookup_timer = None;
        self.host
            .capture_command(crate::host::CaptureCommand::End(self.window_id.clone()));
    }

    pub(crate) fn sync_capture(
        &mut self,
        page: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<CaptureScene> {
        let Some(shown) = self.host.capture_shown(&self.window_id) else {
            self.capture.press = None;
            self.capture.ending = false;
            self.capture.refreshes.settled();
            self.capture.forget_blocks();
            self.forget_painted(window);
            self.give_back_capture_focus(window, cx);
            return None;
        };
        let active = self.active_tab().map(|tab| tab.id.clone());
        if active.as_ref() != Some(&shown.tab) && !self.capture.ending {
            self.end_capture();
        }
        if self.capture.ending {
            self.forget_painted(window);
            self.give_back_capture_focus(window, cx);
            return None;
        }
        let picture = shown.picture.clone()?;
        let pane = self.capture_viewport(page, &shown.tab);
        let size = pane_points(pane);
        let fits = model::frame_fits(size, shown.picture_points);
        if fits {
            self.capture.refreshes.settled();
        } else if self.capture.refreshes.asks_again(size, shown.frame) {
            self.host
                .capture_command(crate::host::CaptureCommand::Refresh(self.window_id.clone()));
        }
        if let Some(press) = self.capture.press.as_mut() {
            press.bounds = size;
        }
        if !self.capture.held_focus || self.natives.holds_focus(window, cx) {
            self.take_capture_focus(window, cx);
        }
        self.follow_frame(pane, shown.frame, fits && shown.current, window, cx);
        if let Some(lookup) = shown.lookup.as_ref() {
            let pressing = self.capture.press.is_some();
            let outcome = self.capture.blocks.answer(lookup, pressing);
            self.apply_blocks(outcome, cx);
        }
        if self.capture.ending {
            self.give_back_capture_focus(window, cx);
            return None;
        }
        self.paint(shown.frame, &picture, shown.picture_points, window);
        let lens = self.place_lens(&picture, shown.picture_points, window, cx);
        Some(CaptureScene {
            pane,
            picture,
            lens,
            blocks_hint: self.capture.blocks.outlines_blocks(),
        })
    }

    fn capture_viewport(&self, page: Rect, tab: &TabId) -> Rect {
        let pane = self.active_pane(page, tab);
        let docked = self
            .host
            .tab_native_views(tab.clone())
            .is_some_and(|views| views.devtools_view.is_some());
        if !docked {
            return pane;
        }
        let scale = crate::scale::current();
        let size = pane_points(pane);
        let layout = self.host.devtools_layout(tab.clone(), [size.0, size.1]);
        let (x, y, w, h) = crate::content::web_slot::page_area(size, layout);
        Rect::new(pane.x + x / scale, pane.y + y / scale, w / scale, h / scale)
    }

    fn paint(
        &mut self,
        frame: u64,
        picture: &Arc<RenderImage>,
        points: (f32, f32),
        window: &mut Window,
    ) {
        let same = self
            .capture
            .painted
            .as_ref()
            .is_some_and(|painted| Arc::ptr_eq(&painted.picture, picture));
        if !same {
            self.forget_painted(window);
        }
        self.capture.painted = Some(Painted {
            frame,
            picture: Arc::clone(picture),
            points,
        });
    }

    fn forget_painted(&mut self, window: &mut Window) {
        if let Some(painted) = self.capture.painted.take() {
            let _ = window.drop_image(painted.picture);
        }
    }

    fn take_capture_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.capture.held_focus = true;
        window.focus(&self.capture.focus, cx);
    }

    fn give_back_capture_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.capture.held_focus) && self.capture.focus.is_focused(window) {
            self.refocus_page(window, cx);
        }
    }

    pub(crate) fn capture_pressed(
        &mut self,
        pane: Rect,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.prevent_default();
        self.capture.press = Some(CapturePress::at(
            page_point(pane, event.position),
            pane_points(pane),
        ));
        self.take_capture_focus(window, cx);
        cx.notify();
    }

    pub(crate) fn capture_moved(
        &mut self,
        pane: Rect,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(press) = self.capture.press.as_mut() else {
            return;
        };
        if event.pressed_button == Some(MouseButton::Left) {
            press.move_to(page_point(pane, event.position));
        } else {
            self.capture.press = None;
        }
        cx.notify();
    }

    pub(crate) fn capture_released(
        &mut self,
        pane: Rect,
        event: &MouseUpEvent,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        let Some(mut press) = self.capture.press.take() else {
            return;
        };
        let point = page_point(pane, event.position);
        press.move_to(point);
        let painted = self
            .capture
            .painted
            .as_ref()
            .map(|painted| (painted.frame, painted.points));
        if let Some(rect) = press.rect().filter(CaptureRect::copies) {
            if let Some((frame, points)) = painted
                && self.host.capture_area(
                    &self.window_id,
                    frame,
                    rect.in_frame(press.bounds, points),
                )
            {
                self.capture.ending = true;
                self.capture.lookup_timer = None;
            }
        } else {
            if press.dragging {
                self.capture.blocks.drop_lens();
            }
            let outcome = self.capture.blocks.click(point);
            self.apply_blocks(outcome, cx);
        }
        cx.notify();
    }

    pub(crate) fn capture_scrolled(
        &mut self,
        pane: Rect,
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if crate::keybindings::primary_held(&event.modifiers) {
            if self.capture.press.is_some() || event.momentum_phase != ScrollPhase::None {
                return;
            }
            let began = matches!(
                event.gesture_phase,
                ScrollPhase::MayBegin | ScrollPhase::Began
            );
            let now = cx.background_executor().now();
            let clock = *self.capture.clock.get_or_insert(now);
            let at = event
                .timestamp
                .unwrap_or_else(|| now.saturating_duration_since(clock));
            let wheel = match event.delta {
                ScrollDelta::Pixels(delta) => blocks::Wheel::Precise(f32::from(delta.y)),
                ScrollDelta::Lines(delta) => blocks::Wheel::Notch(delta.y),
            };
            if self.capture.blocks.wheel(wheel, began, at) {
                cx.notify();
            }
            return;
        }
        self.capture.blocks.scrolled();
        self.host
            .capture_command(crate::host::CaptureCommand::Scrolled(
                self.window_id.clone(),
                crate::host::CaptureWheel {
                    point: page_point(pane, event.position),
                    scrolls: scrolled_points(event.delta),
                },
            ));
        cx.notify();
    }
}
