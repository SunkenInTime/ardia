//! Demand-driven Windows frames, including idle device recovery and manipulation tails.

use super::device_wake::DeviceWake;
use crate::direct_manipulation::DirectManipulationHandler;
use crate::{DrawCoordinator, WindowsWindow, WindowsWindowInner};
use gpui::{DispatchEventResult, PlatformInput};
use gpui_util::ResultExt;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    Graphics::{
        Direct3D11::ID3D11Device,
        DirectManipulation::{DIRECTMANIPULATION_INERTIA, DIRECTMANIPULATION_RUNNING},
        Gdi::ValidateRect,
    },
    UI::WindowsAndMessaging::IsWindow,
};

pub(crate) fn watch_idle(devices: &crate::DirectXDevices, executor: &gpui::ForegroundExecutor) {
    let foreground = executor.to_send();
    crate::fast::atlas_pool::install(
        &devices.fast_idle_flush,
        &devices.device_context,
        move |flush| {
            foreground
                .spawn(async move {
                    flush();
                })
                .detach();
        },
    );
}

/// How long a touchpad contact keeps Direct Manipulation updating before its gesture starts.
const CONTACT_POLL: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct FrameWake {
    pending: parking_lot::Mutex<bool>,
    changed: parking_lot::Condvar,
    pace: parking_lot::Mutex<Pace>,
}

const IDLE_GAP: Duration = Duration::from_micros(16_667);

#[derive(Clone, Copy, Default)]
struct Pace {
    drawing: bool,
    queued_paint: Option<Instant>,
    last_frame: Option<Instant>,
}

impl Pace {
    fn waits_for_vsync(&self, shown_demand: bool, now: Instant) -> bool {
        let recent =
            |at: Option<Instant>| at.is_some_and(|at| now.saturating_duration_since(at) < IDLE_GAP);
        shown_demand && (self.drawing || recent(self.queued_paint) || recent(self.last_frame))
    }
}

impl FrameWake {
    fn note_request(&self) {
        let mut pace = self.pace.lock();
        if pace.drawing {
            pace.last_frame = Some(Instant::now());
        }
    }

    pub(crate) fn request(&self) {
        *self.pending.lock() = true;
        // A replacement GPU thread may start before the previous one exits.
        self.changed.notify_all();
    }

    pub(crate) fn wait(&self, stopped: &AtomicBool, device_notifications: bool) -> bool {
        let mut pending = self.pending.lock();
        while !*pending && !stopped.load(Ordering::Acquire) {
            if device_notifications {
                self.changed.wait(&mut pending);
            } else if self
                .changed
                .wait_for(&mut pending, Duration::from_secs(1))
                .timed_out()
            {
                // Keep recovery available if Windows cannot register a device notification.
                break;
            }
        }
        if stopped.load(Ordering::Acquire) {
            return false;
        }
        *pending = false;
        true
    }
}

pub(crate) struct FrameRequest {
    pending: AtomicBool,
    wake: Arc<FrameWake>,
}

impl FrameRequest {
    pub(crate) fn new(wake: Arc<FrameWake>) -> Self {
        Self {
            pending: AtomicBool::new(false),
            wake,
        }
    }

    pub(crate) fn request(&self) {
        self.wake.note_request();
        // A request already pending has woken the worker, which has yet to take it.
        if !self.pending.swap(true, Ordering::AcqRel) {
            self.wake.request();
        }
    }

    /// Starts scheduling after the window is added to the worker's tracked list.
    pub(crate) fn start(&self) {
        // A creation-time request may have woken the worker before registration.
        self.pending.store(true, Ordering::Release);
        self.wake.request();
    }

    pub(crate) fn take(&self) -> bool {
        self.pending.swap(false, Ordering::AcqRel)
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }
}

/// The VSync worker's side of the schedule: its wake, and the device-removal registration
/// that lets it sleep without polling for device loss.
pub(crate) struct Worker {
    wake: Arc<FrameWake>,
    device_wake: Option<DeviceWake>,
}

impl Worker {
    pub(crate) fn new(wake: Arc<FrameWake>, device: &ID3D11Device) -> Self {
        let device_wake = DeviceWake::start(device, &wake);
        Self { wake, device_wake }
    }

    pub(crate) fn wait(&self, stopped: &AtomicBool) -> bool {
        self.wake.wait(stopped, self.device_wake.is_some())
    }

    pub(crate) fn release_device(&mut self) {
        self.device_wake = None;
    }

    /// Registers for removal of the device that replaced a lost one.
    pub(crate) fn watch(&mut self, device: &ID3D11Device) {
        self.device_wake = DeviceWake::start(device, &self.wake);
    }
}

pub(crate) fn frame_wake(coordinator: &DrawCoordinator) -> Arc<FrameWake> {
    coordinator.fast_frame_wake.clone()
}

/// Takes a window's pending request; the worker redraws only windows that asked for a frame.
pub(crate) fn take_request(hwnd: HWND, request: &FrameRequest) -> bool {
    #[cfg(test)]
    crate::fast::native_tests::before_frame_request(hwnd);
    // The main thread may destroy a window while the VSync thread still holds its handle;
    // skip it instead of letting the caller call RedrawWindow on an invalid HWND.
    let taken = request.take() && unsafe { IsWindow(Some(hwnd)) }.as_bool();
    if taken && crate::window::is_shown_and_not_minimized(hwnd) {
        request.wake.pace.lock().queued_paint = Some(Instant::now());
    }
    taken
}

pub(crate) fn begin_draw(coordinator: &DrawCoordinator) {
    let mut pace = coordinator.fast_frame_wake.pace.lock();
    pace.drawing = true;
    pace.queued_paint = None;
}

pub(crate) fn end_draw(coordinator: &DrawCoordinator) {
    coordinator.fast_frame_wake.pace.lock().drawing = false;
}

/// Waits for the VSync that paces the next frame on the VSync worker thread.
///
/// A worker woken from idle draws at once: DWM has nothing queued for the window, so the
/// Present lands at the next composition anyway, while `DwmFlush` after an idle period tends
/// to return early and fall back to sleeping a full interval. Frames that follow closely stay
/// on VSync, so continuous animation cannot spin.
pub(crate) fn next(
    worker: &Worker,
    vsync: &crate::vsync::VSyncProvider,
    shown_demand: bool,
) -> gpui::FrameRequestSource {
    let pace = *worker.wake.pace.lock();
    if pace.waits_for_vsync(shown_demand, Instant::now()) {
        vsync.wait_for_vsync()
    } else {
        gpui::FrameRequestSource::LocalSchedule
    }
}

pub(crate) fn shown_demand<'a>(
    windows: impl IntoIterator<Item = (HWND, &'a FrameRequest)>,
    is_shown: impl Fn(HWND) -> bool,
) -> bool {
    windows
        .into_iter()
        .any(|(hwnd, request)| request.is_pending() && is_shown(hwnd))
}

pub(crate) fn stop_vsync(stop: Arc<AtomicBool>, coordinator: &DrawCoordinator) {
    // Joining here would deadlock a worker sending a synchronous window message.
    stop.store(true, Ordering::Release);
    coordinator.fast_frame_wake.request();
}

pub(crate) fn new_request(coordinator: &DrawCoordinator) -> Arc<FrameRequest> {
    Arc::new(FrameRequest::new(coordinator.fast_frame_wake.clone()))
}

pub(crate) fn frame_waker(window: &WindowsWindow) -> Option<Rc<dyn Fn()>> {
    let request = window.state.fast_frame_request.clone();
    Some(Rc::new(move || request.request()))
}

pub(crate) fn schedule_frame(window: &WindowsWindow) {
    window.state.fast_frame_request.request();
}

pub(crate) fn on_input(
    window: &WindowsWindow,
    mut callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>,
) {
    #[cfg(test)]
    let hwnd = gpui::PlatformWindow::get_raw_handle(window).0 as usize;
    window
        .state
        .callbacks
        .input
        .set(Some(Box::new(move |event| {
            #[cfg(test)]
            crate::fast::native_tests::input(hwnd);
            let result = callback(event);
            result
        })));
}

pub(crate) fn defer_draw(window: &WindowsWindowInner, handle: HWND) {
    // Validate nested paints now and retry at VSync instead of spinning a modal message loop.
    validate_current_paint(handle);
    window.state.fast_frame_request.request();
}

pub(crate) fn validate_current_paint(handle: HWND) {
    // Retire only the current paint, before callbacks can request another one.
    // A trailing ValidateRect would also erase a concurrent worker invalidation.
    unsafe {
        ValidateRect(Some(handle), None).ok().log_err();
    }
}

/// Keeps Direct Manipulation updating while a touchpad gesture may be in progress.
pub(crate) struct ManipulationFrames {
    request: Arc<FrameRequest>,
    contact_at: Cell<Option<Instant>>,
}

impl ManipulationFrames {
    pub(crate) fn new(request: Arc<FrameRequest>) -> Self {
        Self {
            request,
            contact_at: Cell::new(None),
        }
    }

    pub(crate) fn contact(&self) {
        self.contact_at.set(Some(Instant::now()));
        self.request.request();
    }
}

pub(crate) fn update_manipulation(handler: &DirectManipulationHandler) {
    let frames = &handler.fast_manipulation;
    unsafe {
        handler.update_manager.Update(None).log_err();
        let running = handler.viewport.GetStatus().is_ok_and(|status| {
            status == DIRECTMANIPULATION_RUNNING || status == DIRECTMANIPULATION_INERTIA
        });
        if running {
            frames.contact_at.set(None);
        }
        // Direct Manipulation consumes a contact's pointer messages, so until the gesture
        // starts nothing else requests the frames that run Update.
        let contact = frames
            .contact_at
            .get()
            .is_some_and(|at| at.elapsed() < CONTACT_POLL);
        if running || contact {
            frames.request.request();
        } else {
            frames.contact_at.set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FrameRequest, FrameWake, IDLE_GAP, Pace, begin_draw, end_draw, shown_demand, take_request,
    };
    use crate::DrawCoordinator;
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };
    use windows::Win32::Foundation::HWND;

    #[test]
    fn frames_wait_for_vsync_until_idle() {
        let start = Instant::now();
        let waits = |pace: Pace, after: Duration| pace.waits_for_vsync(true, start + after);

        assert!(!waits(Pace::default(), Duration::ZERO));
        for pace in [
            Pace {
                queued_paint: Some(start),
                ..Pace::default()
            },
            Pace {
                last_frame: Some(start),
                ..Pace::default()
            },
        ] {
            assert!(waits(pace, Duration::ZERO));
            assert!(waits(pace, IDLE_GAP - Duration::from_micros(1)));
            assert!(!waits(pace, IDLE_GAP));
        }
        let drawing = Pace {
            drawing: true,
            ..Pace::default()
        };
        assert!(waits(drawing, IDLE_GAP * 10));
    }

    #[test]
    fn demand_from_only_hidden_or_minimized_windows_never_waits_for_vsync() {
        let now = Instant::now();
        let busy = Pace {
            drawing: true,
            queued_paint: Some(now),
            last_frame: Some(now),
        };
        assert!(busy.waits_for_vsync(true, now));
        assert!(!busy.waits_for_vsync(false, now));
    }

    #[test]
    fn only_a_draw_that_asks_again_keeps_the_next_frame_on_vsync() {
        let coordinator = DrawCoordinator::new();
        let wake = &coordinator.fast_frame_wake;
        let request = FrameRequest::new(wake.clone());

        request.request();
        assert!(wake.pace.lock().last_frame.is_none());

        wake.pace.lock().queued_paint = Some(Instant::now());
        begin_draw(&coordinator);
        assert!(wake.pace.lock().drawing);
        assert!(wake.pace.lock().queued_paint.is_none());
        end_draw(&coordinator);
        assert!(!wake.pace.lock().waits_for_vsync(true, Instant::now()));

        begin_draw(&coordinator);
        request.request();
        end_draw(&coordinator);
        assert!(!wake.pace.lock().drawing);
        assert!(wake.pace.lock().last_frame.is_some());
    }

    #[test]
    fn a_hidden_windows_request_does_not_hold_the_next_frame_on_vsync() {
        use windows::{
            Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow},
            core::w,
        };

        let hwnd = unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("gpui_hidden_pace"),
                Default::default(),
                0,
                0,
                100,
                100,
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        let wake = Arc::new(FrameWake::default());
        let request = FrameRequest::new(wake.clone());
        request.request();
        assert!(take_request(hwnd, &request));
        assert!(wake.pace.lock().queued_paint.is_none());
        unsafe { DestroyWindow(hwnd).unwrap() };
    }

    #[test]
    fn only_a_shown_window_with_a_pending_request_needs_vsync() {
        let wake = Arc::new(FrameWake::default());
        let shown = FrameRequest::new(wake.clone());
        let minimized = FrameRequest::new(wake);
        let windows = || {
            [
                (HWND(0x10 as *mut _), &shown),
                (HWND(0x20 as *mut _), &minimized),
            ]
        };
        let is_shown = |hwnd: HWND| hwnd == HWND(0x10 as *mut _);
        assert!(!shown_demand(windows(), is_shown));
        minimized.request();
        assert!(!shown_demand(windows(), is_shown));
        shown.request();
        assert!(shown_demand(windows(), is_shown));
        assert!(shown.take());
        assert!(!shown_demand(windows(), is_shown));
    }

    #[test]
    fn window_registration_schedules_initial_frame() {
        for (requested, consumed) in [(false, false), (true, false), (true, true)] {
            let wake = Arc::new(FrameWake::default());
            let request = FrameRequest::new(wake.clone());
            if requested {
                request.request();
                assert!(wake.wait(&AtomicBool::new(false), true));
            }
            if consumed {
                assert!(request.take());
            }
            request.start();
            assert!(*wake.pending.lock());
            assert!(wake.wait(&AtomicBool::new(false), true));
            assert!(request.take());
            assert!(!request.take());
            assert!(!*wake.pending.lock());
        }
    }

    #[test]
    fn requests_coalesce_without_invalidating_other_windows() {
        let wake = Arc::new(FrameWake::default());
        let first = FrameRequest::new(wake.clone());
        let second = FrameRequest::new(wake.clone());
        first.request();
        first.request();
        assert!(first.take());
        assert!(!first.take());
        assert!(!second.take());
        assert!(wake.wait(&AtomicBool::new(false), true));
        assert!(!*wake.pending.lock());
    }

    #[test]
    fn stop_wakes_a_sleeping_worker() {
        let wake = Arc::new(FrameWake::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let worker = {
            let wake = wake.clone();
            let stop = stop.clone();
            thread::spawn(move || {
                tx.send(wake.wait(&stop, true)).unwrap();
            })
        };
        assert!(matches!(
            rx.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        stop.store(true, Ordering::Release);
        wake.request();
        assert!(!rx.recv_timeout(Duration::from_secs(2)).unwrap());
        worker.join().unwrap();
    }

    #[test]
    fn replacement_worker_cannot_consume_the_old_workers_stop() {
        let wake = Arc::new(FrameWake::default());
        let old_stop = Arc::new(AtomicBool::new(false));
        let new_stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let workers = [(true, old_stop.clone()), (false, new_stop)].map(|(old, stop)| {
            let wake = wake.clone();
            let tx = tx.clone();
            thread::spawn(move || {
                tx.send((old, wake.wait(&stop, true))).unwrap();
            })
        });
        old_stop.store(true, Ordering::Release);
        wake.request();
        let mut results = [
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        ];
        results.sort_by_key(|(old, _)| *old);
        assert_eq!(results, [(false, true), (true, false)]);
        for worker in workers {
            worker.join().unwrap();
        }
    }
}
