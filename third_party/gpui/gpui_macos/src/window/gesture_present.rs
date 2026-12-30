//! Presents a window synchronously while a trackpad gesture moves it.
//!
//! A `CAMetalDisplayLink` frame reaches the display several refreshes after
//! the link asks for it. While a scroll or pinch gesture is moving the window,
//! the window instead draws right after each event that dirties it and
//! presents with the Core Animation transaction, so its native views move in
//! the same transaction as its GPUI content. The display link comes back once
//! the gesture and its momentum end. `ARDIA_GPUI_GESTURE_PRESENT=0` turns this
//! off.

use super::{
    FrameSource, MacWindowState, frame_drawable, layout_writes, native_views, record_latency_input,
};
use crate::{GesturePhase, GestureTransition, MetalFrames};
use gpui::{
    DispatchEventResult, FrameRequestSource, PlatformFrameSignal, PlatformInput,
    RequestFrameOptions,
};
use objc2::runtime::AnyObject;
use parking_lot::{Mutex, MutexGuard};
use std::{rc::Rc, sync::atomic::Ordering};

fn metal_frames(state: &MacWindowState) -> Option<Rc<MetalFrames>> {
    match &state.frame_source {
        FrameSource::Metal(metal_frames) => Some(metal_frames.clone()),
        FrameSource::DisplayLink(_) => None,
    }
}

pub(super) fn dispatch_event(
    window_state: &Rc<Mutex<MacWindowState>>,
    mut lock: MutexGuard<'_, MacWindowState>,
    native_event: *mut AnyObject,
    event: PlatformInput,
    gesture_phase: Option<GesturePhase>,
) -> Option<DispatchEventResult> {
    let mut callback = lock.event_callback.take()?;
    let metal_frames = metal_frames(&lock);
    if let Some(metal_frames) = &metal_frames {
        lock.dispatching_movement =
            gesture_phase == Some(GesturePhase::Moving) && metal_frames.supports_gesture_present();
        metal_frames.begin_dispatch();
        record_latency_input(metal_frames, native_event, Some(&event));
    }
    drop(lock);
    let result = callback(event);
    crate::fast::composition::complete_event(window_state, native_event, callback, result.clone());
    if let Some(metal_frames) = &metal_frames {
        if gesture_phase == Some(GesturePhase::Moving) {
            window_state.lock().dispatching_movement = false;
        }
        metal_frames.end_dispatch(result.invalidated);
    }
    if let Some(phase) = gesture_phase {
        after_dispatch(window_state, phase);
    }
    Some(result)
}

fn after_dispatch(window_state: &Rc<Mutex<MacWindowState>>, phase: GesturePhase) {
    let Some(metal_frames) = metal_frames(&window_state.lock()) else {
        return;
    };
    if metal_frames.gesture_after_event(phase) == GestureTransition::Enter {
        let mut lock = window_state.lock();
        if lock.closed.load(Ordering::Acquire)
            || lock.in_frame_callback
            || lock.in_commit_frame
            || lock.keeps_drawables_parked()
        {
            metal_frames.abandon_gesture_mode();
            lock.finish_traffic_light_fade();
            return;
        }
        lock.stop_display_link();
        let refresh_interval = refresh_interval(&lock);
        metal_frames.enter_gesture_mode(&mut lock.renderer, refresh_interval);
    }
    present_for(window_state, &metal_frames, Asker::Motion);
}

pub(super) fn present_resize(
    window_state: &Rc<Mutex<MacWindowState>>,
    mut lock: MutexGuard<'_, MacWindowState>,
) {
    if lock.request_frame_callback.is_none()
        || lock.closed.load(Ordering::Acquire)
        || lock.keeps_drawables_parked()
    {
        return;
    }
    lock.commit_request.require_next_frame();
    let Some(frames) = metal_frames(&lock).filter(|frames| frames.supports_gesture_present())
    else {
        drop(lock);
        super::present_commit_frame(window_state);
        return;
    };
    let interval = refresh_interval(&lock);
    lock.pending_material_motion = false;
    frames.enter_material_motion_mode(&mut lock.renderer, interval);
    frames.mark_gesture_wanted();
    drop(lock);
    draw(window_state, &frames);
    schedule_tick(window_state, &frames);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asker {
    Motion,
    Key,
    BeforeCommit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Now,
    AfterCommit,
    AfterFinishedFrame,
}

fn turn_for(asker: Asker, finished_frame_waits: bool) -> Turn {
    match asker {
        Asker::BeforeCommit => Turn::AfterCommit,
        Asker::Motion if finished_frame_waits => Turn::AfterFinishedFrame,
        Asker::Motion | Asker::Key => Turn::Now,
    }
}

pub(super) fn present_if_due(
    window_state: &Rc<Mutex<MacWindowState>>,
    metal_frames: &Rc<MetalFrames>,
) {
    present_for(window_state, metal_frames, Asker::BeforeCommit);
}

fn present_for(
    window_state: &Rc<Mutex<MacWindowState>>,
    metal_frames: &Rc<MetalFrames>,
    asker: Asker,
) {
    if !metal_frames.is_in_gesture_mode() {
        return;
    }
    let turn = {
        let mut lock = window_state.lock();
        if lock.closed.load(Ordering::Acquire) || lock.keeps_drawables_parked() {
            lock.exit_gesture_mode();
            return;
        }
        turn_for(asker, lock.deferred_presents.has_ready())
    };
    if !layout_writes::in_layout_or_display_callback() && metal_frames.gesture_frame_due() {
        match turn {
            Turn::Now => draw(window_state, metal_frames),
            Turn::AfterCommit => schedule_immediate(window_state, metal_frames),
            Turn::AfterFinishedFrame => {}
        }
    }
    schedule_tick(window_state, metal_frames);
}

pub(super) fn answer_key<R>(
    window_state: &Rc<Mutex<MacWindowState>>,
    dispatch: impl FnOnce() -> R,
) -> R {
    let wakes = window_state.lock().frame_wakes;
    let result = dispatch();
    let asked_for_a_frame = window_state.lock().frame_wakes != wakes;
    if asked_for_a_frame {
        present_key(window_state);
    }
    result
}

fn present_key(window_state: &Rc<Mutex<MacWindowState>>) {
    let mut lock = window_state.lock();
    let Some(frames) = metal_frames(&lock).filter(|frames| frames.supports_gesture_present())
    else {
        return;
    };
    if lock.closed.load(Ordering::Acquire)
        || lock.in_frame_callback
        || lock.in_commit_frame
        || lock.keeps_drawables_parked()
        || !(frames.is_attached() || frames.is_in_gesture_mode())
    {
        return;
    }
    if frames.is_attached() {
        lock.stop_display_link();
    }
    let interval = refresh_interval(&lock);
    frames.enter_key_mode(&mut lock.renderer, interval);
    drop(lock);
    frames.mark_gesture_wanted();
    present_for(window_state, &frames, Asker::Key);
}

pub(super) fn schedule_immediate(
    window_state: &Rc<Mutex<MacWindowState>>,
    metal_frames: &Rc<MetalFrames>,
) {
    let window = Rc::downgrade(window_state);
    metal_frames.schedule_immediate(
        || window_state.lock().foreground_executor.clone(),
        move |metal_frames| {
            if let Some(window_state) = window.upgrade() {
                present_for(&window_state, &metal_frames, Asker::Motion);
            }
        },
    );
}

pub(super) fn refresh_interval(state: &MacWindowState) -> f64 {
    state.cached_refresh_interval()
}

fn draw(window_state: &Rc<Mutex<MacWindowState>>, metal_frames: &MetalFrames) {
    let signal_at = PlatformFrameSignal::capture(scheduler::Instant::now);
    let Some(drawable) = frame_drawable::immediate(window_state, |state| {
        !state.closed.load(Ordering::Acquire)
            && !state.keeps_drawables_parked()
            && state.deferred_presents.len() < 2
    }) else {
        return;
    };
    let mut lock = window_state.lock();
    if lock.closed.load(Ordering::Acquire) || lock.keeps_drawables_parked() {
        lock.exit_gesture_mode();
        return;
    }
    if let frame_drawable::FrameTarget::Drawable(acquired) = &drawable
        && !lock.can_draw_acquired(acquired)
    {
        return;
    }
    let Some(mut callback) = lock.request_frame_callback.take() else {
        return;
    };
    if metal_frames.is_attached() {
        lock.request_frame_callback = Some(callback);
        return;
    }
    let requested = lock.commit_request.take();
    metal_frames.begin_gesture_frame();
    lock.frame_drawable_discarded = false;
    lock.in_frame_callback = true;
    lock.last_present_deferred = false;
    lock.renderer.set_display_link_attached(true);
    lock.renderer.set_frame_target(Some(drawable));
    drop(lock);
    callback(RequestFrameOptions {
        signal_at,
        require_presentation: requested,
        signal_source: FrameRequestSource::NativeCallback,
        ..Default::default()
    });
    let mut lock = window_state.lock();
    lock.in_frame_callback = false;
    if lock.deferred_presents.is_empty() {
        lock.flush_pending_traffic_light();
    }
    lock.request_frame_callback = Some(callback);
    let deferred = lock.last_present_deferred;
    let discarded = std::mem::take(&mut lock.frame_drawable_discarded);
    let used_drawable = if metal_frames.is_attached() {
        true
    } else {
        let unused = lock.renderer.set_frame_target(None);
        lock.renderer.set_display_link_attached(false);
        !discarded && unused.is_none()
    };
    if discarded && !lock.closed.load(Ordering::Acquire) {
        lock.commit_request.require_next_frame();
        metal_frames.mark_gesture_wanted();
    }
    drop(lock);
    metal_frames.end_gesture_frame(used_drawable, deferred);
    native_views::check_pointer_after_frame(window_state);
}

pub(super) fn schedule_tick(window_state: &Rc<Mutex<MacWindowState>>, metal_frames: &MetalFrames) {
    let Some(delay) = metal_frames.schedule_gesture_tick() else {
        return;
    };
    let lock = window_state.lock();
    let foreground_executor = lock.foreground_executor.clone();
    let wait = wait_for_tick(
        &lock.background_executor,
        delay,
        metal_frames.arm_gesture_frame(delay),
    );
    drop(lock);
    let window_state = Rc::downgrade(window_state);
    let timer = foreground_executor.spawn(async move {
        if wait.await
            && let Some(window_state) = window_state.upgrade()
        {
            tick(&window_state);
        }
    });
    metal_frames.set_gesture_timer(timer);
}

fn wait_for_tick(
    executor: &gpui::BackgroundExecutor,
    delay: std::time::Duration,
    frame: Option<futures::channel::oneshot::Receiver<()>>,
) -> impl Future<Output = bool> + use<> {
    let timer = frame
        .is_none()
        .then(|| executor.scheduler_executor().scheduler().timer(delay));
    async move {
        if let Some(frame) = frame {
            if frame.await.is_err() {
                return false;
            }
        } else if let Some(timer) = timer {
            timer.await;
        }
        layout_writes::after_callbacks().await;
        true
    }
}

fn tick(window_state: &Rc<Mutex<MacWindowState>>) {
    let metal_frames = {
        let mut lock = window_state.lock();
        let Some(metal_frames) = metal_frames(&lock) else {
            return;
        };
        if lock.closed.load(Ordering::Acquire) || lock.keeps_drawables_parked() {
            metal_frames.gesture_tick_fired();
            lock.exit_gesture_mode();
            return;
        }
        metal_frames
    };
    metal_frames.gesture_tick_fired();
    if metal_frames.gesture_tick() == GestureTransition::Exit {
        let mut lock = window_state.lock();
        metal_frames.exit_gesture_mode(&mut lock.renderer);
        lock.finish_traffic_light_fade();
        let has_work = lock.frame_demand.pending()
            || lock.commit_request.is_pending()
            || lock.commit_request.requested()
            || lock.unpresented_frames > 0
            || lock.pending_material_motion
            || lock.drawable_acquisition.is_pending()
            || !lock.deferred_presents.is_empty()
            || lock.native_window().inLiveResize();
        if lock.present_mode.finish_gesture(has_work) {
            lock.start_display_link(window_state);
        } else {
            lock.link_detach_task.take();
        }
        return;
    }
    present_for(window_state, &metal_frames, Asker::Motion);
}

#[cfg(test)]
mod tests {
    use super::super::deferred_presents::{DeferredPresents, Pending, Supersedes};
    use super::*;
    use futures::FutureExt;
    use std::{cell::Cell, collections::VecDeque, time::Duration};

    struct GpuFrame(Rc<Cell<bool>>);

    impl Pending for GpuFrame {
        fn is_ready(&self) -> bool {
            self.0.get()
        }

        fn is_stale(&self) -> bool {
            false
        }
    }

    struct Contents(Vec<usize>);

    impl Supersedes for Contents {
        fn over(self, older: Self) -> Self {
            Contents(older.0.into_iter().chain(self.0).collect())
        }
    }

    #[derive(Default)]
    struct SwipedWindow {
        queue: DeferredPresents<GpuFrame, Contents>,
        with_gpu: VecDeque<Rc<Cell<bool>>>,
        notified: bool,
        observing_commit: bool,
        uncommitted: Option<usize>,
        after_commit: bool,
        wanted: bool,
        drawn: usize,
        shown: usize,
        draws_over_finished: usize,
        draws_before_commit: usize,
    }

    impl SwipedWindow {
        fn present(&mut self, asker: Asker, turn: impl Fn(Asker, bool, bool) -> Turn) {
            let finished = self.queue.has_ready();
            if !self.wanted {
                return;
            }
            match turn(asker, finished, self.observing_commit) {
                Turn::Now if self.queue.len() < 2 => {}
                Turn::AfterCommit => {
                    self.after_commit = true;
                    return;
                }
                Turn::Now | Turn::AfterFinishedFrame => return,
            }
            self.draws_over_finished += usize::from(finished);
            self.draws_before_commit += usize::from(self.uncommitted.is_some());
            self.wanted = false;
            self.drawn += 1;
            let ready = Rc::new(Cell::new(false));
            self.with_gpu.push_back(ready.clone());
            self.queue.push(GpuFrame(ready), Contents(vec![self.drawn]));
        }

        fn gpu_finishes(&mut self) {
            if let Some(ready) = self.with_gpu.pop_front() {
                ready.set(true);
                self.notified = true;
            }
        }

        fn main_queue_hears(&mut self) {
            self.observing_commit |= std::mem::take(&mut self.notified);
        }

        fn run_loop_waits(&mut self, turn: impl Fn(Asker, bool, bool) -> Turn) {
            if std::mem::take(&mut self.observing_commit)
                && let Some((_, Contents(frames))) = self.queue.take_ready()
            {
                self.uncommitted = frames.last().copied();
                self.present(Asker::BeforeCommit, &turn);
            }
            self.shown = self.uncommitted.take().unwrap_or(self.shown);
            if std::mem::take(&mut self.after_commit) {
                self.present(Asker::Motion, &turn);
            }
        }

        fn run(mut code: u32, steps: u32, turn: impl Fn(Asker, bool, bool) -> Turn) -> Self {
            let mut window = Self::default();
            for _ in 0..steps {
                match code % 5 {
                    0 => window.wanted = true,
                    1 => window.present(Asker::Motion, &turn),
                    2 => window.gpu_finishes(),
                    3 => window.main_queue_hears(),
                    _ => window.run_loop_waits(&turn),
                }
                code /= 5;
            }
            for _ in 0..4 {
                window.gpu_finishes();
                window.main_queue_hears();
                window.run_loop_waits(&turn);
                window.present(Asker::Motion, &turn);
            }
            window
        }
    }

    #[test]
    fn a_finished_frame_is_on_screen_before_motion_draws_the_next_one() {
        const STEPS: u32 = 7;
        let (mut over_finished, mut before_commit, mut before_the_main_queue_hears) = (0, 0, 0);
        for code in 0..5u32.pow(STEPS) {
            let window = SwipedWindow::run(code, STEPS, |asker, ready, _| turn_for(asker, ready));
            assert_eq!(window.draws_over_finished, 0, "sequence {code}");
            assert_eq!(window.draws_before_commit, 0, "sequence {code}");
            assert!(!window.wanted, "sequence {code} left a frame undrawn");
            assert_eq!(
                window.shown, window.drawn,
                "sequence {code} never showed its newest frame"
            );
            let unguarded = SwipedWindow::run(code, STEPS, |_, _, _| Turn::Now);
            over_finished += unguarded.draws_over_finished;
            before_commit += unguarded.draws_before_commit;
            before_the_main_queue_hears += SwipedWindow::run(code, STEPS, |asker, _, observing| {
                turn_for(asker, observing)
            })
            .draws_over_finished;
        }
        assert!(
            over_finished > 0 && before_commit > 0,
            "drawing at once does both"
        );
        assert!(
            before_the_main_queue_hears > 0,
            "waiting only for the commit observer misses a frame the GPU just finished"
        );
    }

    #[test]
    fn a_key_press_draws_at_once_even_over_a_finished_frame() {
        assert_eq!(turn_for(Asker::Key, true), Turn::Now);
        assert_eq!(turn_for(Asker::Key, false), Turn::Now);
        assert_eq!(turn_for(Asker::Motion, false), Turn::Now);
    }

    #[gpui::test]
    fn a_busy_main_turn_does_not_delay_the_next_refresh(cx: &mut gpui::TestAppContext) {
        let refresh = Duration::from_secs_f64(1. / 120.);
        let wait = wait_for_tick(&cx.background_executor, refresh, None);
        cx.background_executor.advance_clock(refresh);
        cx.run_until_parked();
        assert_eq!(wait.now_or_never(), Some(true));
    }

    #[gpui::test]
    fn a_superseded_frame_does_not_fire_the_new_tick(cx: &mut gpui::TestAppContext) {
        let (sender, receiver) = futures::channel::oneshot::channel();
        let wait = wait_for_tick(&cx.background_executor, Duration::ZERO, Some(receiver));
        drop(sender);
        assert_eq!(wait.now_or_never(), Some(false));
    }
}
