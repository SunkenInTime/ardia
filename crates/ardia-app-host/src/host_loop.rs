use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::offset_of;
use std::os::fd::RawFd;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::rc::{Rc, Weak};
use std::sync::Mutex;
use std::thread::ThreadId;
use std::time::Duration;

use ardia_engine::engine_api::{
    ARDIA_ENGINE_FD_READABLE, ARDIA_ENGINE_FD_WRITABLE, ARDIA_ENGINE_OK,
    ARDIA_ENGINE_SURFACE_WAYLAND, ARDIA_ENGINE_SURFACE_X11, ArdiaEngineApi, ArdiaEngineDisplay,
    DetachWindowFn, HostCallFn, PostTaskFn, SetDisplayDispatchFn, UnwatchFdFn, WatchFdFn,
};
use gpui_platform::{
    ATTACHED_NEEDS_X11, FdInterest, HostLoop, HostWatch, HostWaylandDisplay, NativeViewFrame,
    NativeViewNotice,
};
use serde_json::{Value, json};

use super::native_notices::{self, notice_watch_ended, parse_notice};

type Task = Box<dyn FnOnce()>;
type Ready = Box<dyn FnMut()>;

struct TabDrag {
    window: u64,
    drop: Box<dyn FnOnce(u64, f32, f32)>,
}

struct Watch {
    engine_watch: u64,
    ready: Option<Ready>,
}

#[derive(Default)]
struct Registry {
    next: u64,
    tasks: HashMap<u64, Task>,
    watches: HashMap<u64, Watch>,
    tab_drag: Option<TabDrag>,
}

impl Registry {
    fn mint(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
    static DISPLAY_DISPATCH: RefCell<Option<Box<dyn FnMut()>>> = RefCell::new(None);
    static NOTICE_WATCH_DUE: Cell<bool> = const { Cell::new(false) };
    static NOTICE_WATCH_RENEWING: Cell<bool> = const { Cell::new(false) };
    static NOTICE_TABLE: RefCell<Weak<TableLoop>> = const { RefCell::new(Weak::new()) };
}

unsafe extern "C" fn native_notice(_context: *mut c_void, json: *const c_char) {
    let json = if json.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(json) }
            .to_string_lossy()
            .into_owned()
    };
    let ended = notice_watch_ended(&json);
    let notice = parse_notice(&json);
    if !native_notices::listening() {
        return;
    }
    if let Some(notice) = notice {
        native_notices::take(notice);
    }
    if ended {
        return;
    }
    if let Some(table) = NOTICE_TABLE.with_borrow(Weak::upgrade) {
        native_notices::hold_the_rest_of_this_turn();
        table.post_task(Duration::ZERO, Box::new(native_notices::start_a_turn));
        NOTICE_WATCH_DUE.set(true);
        table.watch_for_due_notices();
    }
}

pub(crate) fn clipboard_write_args(text: &str) -> String {
    json!({ "op": "writeClipboardText", "text": text }).to_string()
}

pub(crate) fn place_args(view: u64, placement: &NativeViewFrame, seq: u64) -> String {
    let mut args = json!({
        "view": view.to_string(),
        "seq": seq.to_string(),
        "x": placement.frame.origin.x,
        "y": placement.frame.origin.y,
        "width": placement.frame.size.width,
        "height": placement.frame.size.height,
        "clipX": placement.visible.origin.x - placement.frame.origin.x,
        "clipY": placement.visible.origin.y - placement.frame.origin.y,
        "clipWidth": placement.visible.size.width,
        "clipHeight": placement.visible.size.height,
        "scale": placement.scale,
    });
    let radii = placement.radii;
    if radii != gpui::Corners::default() {
        args["radii"] = json!([
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left
        ]);
    }
    args.to_string()
}

static DISPLAY_DISPATCH_THREAD: Mutex<Option<ThreadId>> = Mutex::new(None);

fn remember_display_dispatch_thread(installed: bool) {
    if let Ok(mut thread) = DISPLAY_DISPATCH_THREAD.lock() {
        *thread = installed.then(|| std::thread::current().id());
    }
}

fn display_dispatch_belongs_here() -> bool {
    DISPLAY_DISPATCH_THREAD
        .lock()
        .map(|thread| thread.is_none_or(|id| id == std::thread::current().id()))
        .unwrap_or(true)
}

unsafe extern "C" fn run_display_dispatch(_context: *mut c_void) {
    if !display_dispatch_belongs_here() {
        log::error!(
            "the engine ran the GPUI Wayland dispatch off the thread that installed it; skipping it, so the app sees no key events and claims no keys"
        );
        return;
    }
    let taken = DISPLAY_DISPATCH.with(|slot| slot.try_borrow_mut().ok()?.take());
    let Some(mut dispatch) = taken else {
        return;
    };
    if catch_unwind(AssertUnwindSafe(&mut dispatch)).is_err() {
        log::error!("a GPUI Wayland dispatch panicked on the engine's loop");
    }
    DISPLAY_DISPATCH.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut()
            && slot.is_none()
        {
            *slot = Some(dispatch);
        }
    });
}

unsafe extern "C" fn ignore_reply(_context: *mut c_void, _json: *const c_char) {}

pub(crate) fn clipboard_write_refusal(json: &str) -> Option<String> {
    serde_json::from_str::<Value>(json)
        .ok()?
        .get("error")
        .map(Value::to_string)
}

const ROUNDS_PAGES: &str = "ArdiaShell.roundPageCorners";

thread_local! {
    static PAGE_CORNERS: Cell<Option<bool>> = const { Cell::new(None) };
}

fn rounds_pages(info: &str) -> bool {
    serde_json::from_str::<Value>(info).is_ok_and(|info| {
        info["capabilities"]
            .as_array()
            .is_some_and(|listed| listed.iter().any(|item| item == ROUNDS_PAGES))
    })
}

unsafe extern "C" fn host_described(_context: *mut c_void, json: *const c_char) {
    if !json.is_null() {
        let info = unsafe { CStr::from_ptr(json) }.to_string_lossy();
        PAGE_CORNERS.set(Some(rounds_pages(&info)));
    }
}

fn parse_tab_drop(json: &str) -> Option<(u64, f32, f32)> {
    let value: Value = serde_json::from_str(json).ok()?;
    if value.get("error").is_some() {
        return None;
    }
    let surface = value.get("surface")?.as_str()?.parse().ok()?;
    let x = value.get("x")?.as_f64()? as f32;
    let y = value.get("y")?.as_f64()? as f32;
    (x.is_finite() && y.is_finite()).then_some((surface, x, y))
}

unsafe extern "C" fn tab_dropped(_context: *mut c_void, json: *const c_char) {
    let drag = REGISTRY.with_borrow_mut(|registry| registry.tab_drag.take());
    let Some(drag) = drag else { return };
    if !json.is_null()
        && let Ok(json) = unsafe { CStr::from_ptr(json) }.to_str()
        && let Some((surface, x, y)) = parse_tab_drop(json)
        && catch_unwind(AssertUnwindSafe(|| (drag.drop)(surface, x, y))).is_err()
    {
        log::error!("a GPUI tab drop panicked on the engine's loop");
    }
}

unsafe extern "C" fn clipboard_written(_context: *mut c_void, json: *const c_char) {
    if json.is_null() {
        return;
    }
    let json = unsafe { CStr::from_ptr(json) }.to_string_lossy();
    if let Some(error) = clipboard_write_refusal(&json) {
        log::warn!("the engine did not put the app's copy on the clipboard: {error}");
    }
}

fn context(id: u64) -> *mut c_void {
    id as usize as *mut c_void
}

fn id_of(context: *mut c_void) -> u64 {
    context as usize as u64
}

unsafe extern "C" fn run_task(context: *mut c_void) {
    let id = id_of(context);
    let task = REGISTRY.with(|registry| {
        registry
            .try_borrow_mut()
            .ok()
            .and_then(|mut registry| registry.tasks.remove(&id))
    });
    if let Some(task) = task
        && catch_unwind(AssertUnwindSafe(task)).is_err()
    {
        log::error!("a GPUI task panicked on the engine's loop");
    }
}

unsafe extern "C" fn fd_ready(context: *mut c_void, _fd: i32, _ready: u32) {
    let id = id_of(context);
    let taken = REGISTRY.with(|registry| {
        registry
            .try_borrow_mut()
            .ok()
            .and_then(|mut registry| registry.watches.get_mut(&id)?.ready.take())
    });
    let Some(mut ready) = taken else {
        return;
    };
    if catch_unwind(AssertUnwindSafe(&mut ready)).is_err() {
        log::error!("a GPUI fd callback panicked on the engine's loop");
    }
    REGISTRY.with(|registry| {
        if let Ok(mut registry) = registry.try_borrow_mut()
            && let Some(watch) = registry.watches.get_mut(&id)
            && watch.ready.is_none()
        {
            watch.ready = Some(ready);
        }
    });
}

fn interest_bits(interest: FdInterest) -> u32 {
    let mut bits = 0;
    if interest.readable {
        bits |= ARDIA_ENGINE_FD_READABLE;
    }
    if interest.writable {
        bits |= ARDIA_ENGINE_FD_WRITABLE;
    }
    bits
}

fn check_display(table: &ArdiaEngineApi) -> anyhow::Result<Option<HostWaylandDisplay>> {
    let Some(display) = table.display else {
        return Ok(None);
    };
    let display = unsafe { display() };
    if display.is_null() {
        return Ok(None);
    }
    let size = unsafe { display.cast::<u32>().read() } as usize;
    if size < offset_of!(ArdiaEngineDisplay, name) {
        return Ok(None);
    }
    let kind = unsafe { (*display).kind };
    if kind == ARDIA_ENGINE_SURFACE_WAYLAND {
        let native = table.wayland_display().and_then(NonNull::new);
        anyhow::ensure!(
            native.is_some() && table.set_display_dispatch.is_some(),
            "the engine runs on Wayland without sharing its display, and {ATTACHED_NEEDS_X11}"
        );
        return Ok(native.map(|display| unsafe { HostWaylandDisplay::new(display) }));
    }
    if kind != ARDIA_ENGINE_SURFACE_X11 || size < offset_of!(ArdiaEngineDisplay, native_display) {
        return Ok(None);
    }
    let name = unsafe { (*display).name };
    if name.is_null() {
        return Ok(None);
    }
    let engine = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    let ours = std::env::var("DISPLAY").unwrap_or_default();
    anyhow::ensure!(
        engine.is_empty() || engine == ours,
        "the engine draws on X display {engine:?} but the app would open {ours:?}"
    );
    Ok(None)
}

pub struct TableLoop {
    post_task: PostTaskFn,
    watch_fd: WatchFdFn,
    unwatch_fd: UnwatchFdFn,
    wayland_display: Option<HostWaylandDisplay>,
    set_display_dispatch: Option<SetDisplayDispatchFn>,
    host_call: Option<HostCallFn>,
    detach_window: Option<DetachWindowFn>,
    stopped: Cell<bool>,
    this: RefCell<Weak<TableLoop>>,
}

impl TableLoop {
    pub fn from_table(table: &ArdiaEngineApi) -> anyhow::Result<Rc<Self>> {
        let (Some(post_task), Some(watch_fd), Some(unwatch_fd)) =
            (table.post_task, table.watch_fd, table.unwatch_fd)
        else {
            anyhow::bail!(
                "this engine (API version {}) can't run the app's tasks on its loop: it has no postTask, watchFd or unwatchFd",
                table.version
            );
        };
        let wayland_display = check_display(table)?;
        let table_loop = Rc::new(Self {
            post_task,
            watch_fd,
            unwatch_fd,
            wayland_display,
            set_display_dispatch: table.set_display_dispatch,
            host_call: table.host_call,
            detach_window: table.detach_window,
            stopped: Cell::new(false),
            this: RefCell::new(Weak::new()),
        });
        *table_loop.this.borrow_mut() = Rc::downgrade(&table_loop);
        Ok(table_loop)
    }

    fn call_host(
        &self,
        verb: &str,
        args: &str,
        window: u64,
        reply: unsafe extern "C" fn(*mut c_void, *const c_char),
    ) -> bool {
        let Some(host_call) = self.host_call else {
            return false;
        };
        if self.stopped.get() {
            return false;
        }
        let (Ok(verb), Ok(args)) = (CString::new(verb), CString::new(args)) else {
            return false;
        };
        unsafe {
            host_call(
                verb.as_ptr(),
                args.as_ptr(),
                window,
                reply,
                std::ptr::null_mut(),
            )
        };
        true
    }

    fn watch_for_due_notices(&self) {
        if NOTICE_WATCH_RENEWING.replace(true) {
            return;
        }
        while NOTICE_WATCH_DUE.replace(false) {
            self.ask_for_native_notice();
        }
        NOTICE_WATCH_RENEWING.set(false);
    }

    fn ask_for_native_notice(&self) {
        if self.wayland_display.is_none() {
            return;
        }
        if native_notices::listening() {
            self.call_host("wayland.watchPages", "{}", 0, native_notice);
        }
    }

    pub fn stop(&self) {
        if self.stopped.replace(true) {
            return;
        }
        if let Some(set_display_dispatch) = self.set_display_dispatch
            && self.wayland_display.is_some()
        {
            unsafe { set_display_dispatch(None, std::ptr::null_mut()) };
        }
        let dispatch = DISPLAY_DISPATCH.with(|slot| slot.try_borrow_mut().ok()?.take());
        drop(dispatch);
        remember_display_dispatch_thread(false);
        native_notices::stop_listening();
        NOTICE_TABLE.take();
        REGISTRY.with_borrow_mut(|registry| registry.tab_drag.take());
        let (watches, tasks) = REGISTRY.with_borrow_mut(|registry| {
            (
                std::mem::take(&mut registry.watches),
                std::mem::take(&mut registry.tasks),
            )
        });
        for watch in watches.values() {
            unsafe { (self.unwatch_fd)(watch.engine_watch) };
        }
        drop(watches);
        drop(tasks);
    }
}

impl HostLoop for TableLoop {
    fn watch_fd(
        &self,
        fd: RawFd,
        interest: FdInterest,
        callback: Box<dyn FnMut()>,
    ) -> anyhow::Result<HostWatch> {
        anyhow::ensure!(!self.stopped.get(), "the engine is stopping");
        let id = REGISTRY.with_borrow_mut(|registry| {
            let id = registry.mint();
            registry.watches.insert(
                id,
                Watch {
                    engine_watch: 0,
                    ready: Some(callback),
                },
            );
            id
        });
        let engine_watch =
            unsafe { (self.watch_fd)(fd, interest_bits(interest), fd_ready, context(id)) };
        if engine_watch == 0 {
            let refused = REGISTRY.with_borrow_mut(|registry| registry.watches.remove(&id));
            drop(refused);
            anyhow::bail!("the engine wouldn't watch fd {fd}");
        }
        REGISTRY.with_borrow_mut(|registry| {
            if let Some(watch) = registry.watches.get_mut(&id) {
                watch.engine_watch = engine_watch;
            }
        });
        Ok(HostWatch(id))
    }

    fn unwatch(&self, watch: HostWatch) {
        let removed = REGISTRY.with_borrow_mut(|registry| registry.watches.remove(&watch.0));
        if let Some(removed) = removed {
            if !self.stopped.get() && removed.engine_watch != 0 {
                unsafe { (self.unwatch_fd)(removed.engine_watch) };
            }
            drop(removed);
        }
    }

    fn post_task(&self, delay: Duration, task: Box<dyn FnOnce()>) {
        if self.stopped.get() {
            drop(task);
            return;
        }
        let id = REGISTRY.with_borrow_mut(|registry| {
            let id = registry.mint();
            registry.tasks.insert(id, task);
            id
        });
        let micros = u64::try_from(delay.as_micros()).unwrap_or(u64::MAX);
        let status = unsafe { (self.post_task)(micros, run_task, context(id)) };
        if status != ARDIA_ENGINE_OK {
            let refused = REGISTRY.with_borrow_mut(|registry| registry.tasks.remove(&id));
            drop(refused);
        }
    }

    fn request_quit(&self) {
        ardia_app::hosted_desktop::request_quit();
    }

    fn wayland_display(&self) -> Option<HostWaylandDisplay> {
        self.wayland_display
    }

    fn set_display_dispatch(&self, dispatch: Option<Box<dyn FnMut()>>) {
        let Some(set_display_dispatch) = self.set_display_dispatch else {
            return;
        };
        if self.stopped.get() || self.wayland_display.is_none() {
            return;
        }
        let install = dispatch.is_some();
        let previous = DISPLAY_DISPATCH.with(|slot| {
            slot.try_borrow_mut()
                .ok()
                .map(|mut slot| std::mem::replace(&mut *slot, dispatch))
        });
        drop(previous);
        remember_display_dispatch_thread(install);
        let callback = install.then_some(run_display_dispatch as unsafe extern "C" fn(*mut c_void));
        unsafe { set_display_dispatch(callback, std::ptr::null_mut()) };
    }

    fn start_tab_drag(
        &self,
        window: u64,
        origin: u64,
        serial: u32,
        drop: Box<dyn FnOnce(u64, f32, f32)>,
    ) -> bool {
        if self.stopped.get()
            || self.host_call.is_none()
            || self.wayland_display.is_none()
            || REGISTRY.with_borrow(|registry| registry.tab_drag.is_some())
        {
            return false;
        }
        REGISTRY.with_borrow_mut(|registry| registry.tab_drag = Some(TabDrag { window, drop }));
        self.call_host(
            "wayland.dragTab",
            &json!({"origin": origin.to_string(), "serial": serial.to_string()}).to_string(),
            window,
            tab_dropped,
        );
        REGISTRY.with_borrow(|registry| registry.tab_drag.is_some())
    }

    fn cancel_tab_drag(&self) -> bool {
        let Some(window) =
            REGISTRY.with_borrow(|registry| registry.tab_drag.as_ref().map(|d| d.window))
        else {
            return false;
        };
        self.call_host("wayland.cancelTabDrag", "{}", window, ignore_reply);
        true
    }

    fn set_native_keyboard(&self, window: u64, view: Option<u64>) {
        if window == 0 {
            return;
        }
        let args = match view {
            Some(view) => json!({ "view": view.to_string() }),
            None => json!({ "view": null }),
        };
        self.call_host("keyboard.native", &args.to_string(), window, ignore_reply);
    }

    fn claim_native_key(&self, time: u32, key: u32) {
        if self.wayland_display.is_none() {
            return;
        }
        let args = json!({ "time": time, "key": key });
        self.call_host("keyboard.claim", &args.to_string(), 0, ignore_reply);
    }

    fn place_native_view(&self, window: u64, view: u64, placement: NativeViewFrame, seq: u64) {
        if window == 0 || view == 0 || self.wayland_display.is_none() {
            return;
        }
        self.call_host(
            "page.place",
            &place_args(view, &placement, seq),
            window,
            ignore_reply,
        );
    }

    fn rounds_page_corners(&self) -> bool {
        if self.wayland_display.is_none() {
            return false;
        }
        if PAGE_CORNERS.get().is_none() {
            PAGE_CORNERS.set(Some(false));
            self.call_host("host.info", "{}", 0, host_described);
        }
        PAGE_CORNERS.get() == Some(true)
    }

    fn watch_native_views(&self, notice: Box<dyn FnMut(NativeViewNotice)>) {
        if self.stopped.get() || self.wayland_display.is_none() {
            return;
        }
        NOTICE_TABLE.set(self.this.borrow().clone());
        let first = native_notices::listen(notice);
        if first {
            self.ask_for_native_notice();
        }
    }

    fn settle_native_view_notices(&self) {
        native_notices::settle_for_drawing(|| self.watch_for_due_notices());
    }

    fn native_view_attached(&self, window: u64, view: u64, generation: u64, attached: bool) {
        if window == 0 || view == 0 || self.wayland_display.is_none() {
            return;
        }
        let args = json!({
            "view": view.to_string(),
            "generation": generation.to_string(),
            "attached": attached,
        });
        self.call_host("page.attached", &args.to_string(), window, ignore_reply);
    }

    fn write_clipboard_text(&self, text: String) -> bool {
        self.wayland_display.is_some()
            && self.call_host(
                "engine.op",
                &clipboard_write_args(&text),
                0,
                clipboard_written,
            )
    }

    fn window_closing(&self, window: u64) {
        let Some(detach_window) = self.detach_window else {
            return;
        };
        if self.stopped.get() || window == 0 {
            return;
        }
        unsafe { detach_window(window) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_or_invalid_drag_is_never_a_desktop_drop() {
        for reply in [
            r#"{"error":"no reply"}"#,
            r#"{"surface":"0","x":0,"y":0,"error":"cancelled"}"#,
            r#"{"surface":"0","x":1e100,"y":0}"#,
            r#"{"surface":"0"}"#,
            r#"{"x":1,"y":2}"#,
        ] {
            assert_eq!(parse_tab_drop(reply), None);
        }
        assert_eq!(
            parse_tab_drop(r#"{"surface":"0","x":0,"y":0}"#),
            Some((0, 0., 0.))
        );
        assert_eq!(
            parse_tab_drop(r#"{"surface":"9999999999999999","x":-0.25,"y":123.5}"#),
            Some((9999999999999999, -0.25, 123.5))
        );
    }

    #[test]
    fn a_copy_on_a_shared_display_asks_the_engine_to_write_its_clipboard() {
        let args: Value =
            serde_json::from_str(&clipboard_write_args("a\u{0}b \"quoted\"\nline")).unwrap();
        assert_eq!(
            args,
            json!({ "op": "writeClipboardText", "text": "a\u{0}b \"quoted\"\nline" })
        );
        assert!(!clipboard_write_args("a\u{0}b").contains('\u{0}'));
        assert_eq!(clipboard_write_refusal(r#"{"ok":true}"#), None);
        assert_eq!(
            clipboard_write_refusal(r#"{"error":"unsupported"}"#).as_deref(),
            Some("\"unsupported\"")
        );
        assert_eq!(clipboard_write_refusal("garbage"), None);
    }

    #[test]
    fn engine_notices_name_a_page_and_what_happened_to_it() {
        assert_eq!(
            parse_notice(r#"{"page":"140737","event":"focused"}"#),
            Some(NativeViewNotice::Focused(140737))
        );
        assert_eq!(
            parse_notice(r#"{"page":"9","event":"gone"}"#),
            Some(NativeViewNotice::Gone(9))
        );
        assert_eq!(
            parse_notice(r#"{"page":"9","event":"committed","seq":"41"}"#),
            Some(NativeViewNotice::Committed(9, 41))
        );
        assert_eq!(
            parse_notice(r#"{"page":"9","event":"pointer_locked"}"#),
            Some(NativeViewNotice::PointerLock(9, true))
        );
        assert_eq!(
            parse_notice(r#"{"page":"9","event":"pointer_unlocked"}"#),
            Some(NativeViewNotice::PointerLock(9, false))
        );
        for odd in [
            r#"{"page":"9","event":"committed"}"#,
            r#"{"page":"9","event":"committed","seq":"0"}"#,
            r#"{"page":"9","event":"committed","seq":41}"#,
            r#"{"page":"0","event":"gone"}"#,
            r#"{"page":"x","event":"gone"}"#,
            r#"{"page":"9","event":"moved"}"#,
            r#"{"page":9,"event":"gone"}"#,
            "not json",
        ] {
            assert_eq!(parse_notice(odd), None, "{odd}");
        }
    }

    #[test]
    fn an_engine_error_or_garbage_ends_the_watch_and_a_notice_keeps_it() {
        assert!(notice_watch_ended(r#"{"error":"Ardia is quitting"}"#));
        assert!(notice_watch_ended(""));
        assert!(!notice_watch_ended(r#"{"page":"9","event":"gone"}"#));
    }

    #[test]
    fn only_an_engine_that_says_it_rounds_pages_gets_them_at_the_windows_edge() {
        assert!(rounds_pages(
            r#"{"capabilities":["ArdiaShell.extensionWindows","ArdiaShell.roundPageCorners"]}"#
        ));
        for older in [
            r#"{"capabilities":["ArdiaShell.extensionWindows"]}"#,
            r#"{"capabilities":"ArdiaShell.roundPageCorners"}"#,
            r#"{"error":"not started"}"#,
            "",
        ] {
            assert!(!rounds_pages(older), "{older}");
        }
    }

    #[test]
    fn a_page_is_placed_with_its_frame_and_a_clip_relative_to_that_frame() {
        let placement = NativeViewFrame {
            frame: gpui::Bounds {
                origin: gpui::point(10, 20),
                size: gpui::size(800, 600),
            },
            visible: gpui::Bounds {
                origin: gpui::point(110, 20),
                size: gpui::size(300, 600),
            },
            scale: 1.5,
            radii: gpui::Corners::default(),
        };
        let args: Value = serde_json::from_str(&place_args(77, &placement, 12)).unwrap();
        assert_eq!(args["view"], "77");
        assert_eq!(args["seq"], "12");
        assert_eq!(
            [&args["x"], &args["y"], &args["width"], &args["height"]],
            [&json!(10), &json!(20), &json!(800), &json!(600)]
        );
        assert_eq!(
            [
                &args["clipX"],
                &args["clipY"],
                &args["clipWidth"],
                &args["clipHeight"]
            ],
            [&json!(100), &json!(0), &json!(300), &json!(600)]
        );
        assert_eq!(args["scale"], 1.5);
        assert!(args.get("radii").is_none(), "a square view says nothing");
        let popup = NativeViewFrame {
            radii: gpui::Corners {
                top_left: 12.0,
                top_right: 11.0,
                bottom_right: 10.0,
                bottom_left: 9.0,
            },
            ..placement
        };
        let args: Value = serde_json::from_str(&place_args(77, &popup, 13)).unwrap();
        assert_eq!(args["radii"], json!([12.0, 11.0, 10.0, 9.0]));
    }

    #[test]
    fn a_wayland_dispatch_runs_only_on_the_thread_that_installed_it() {
        remember_display_dispatch_thread(true);
        assert!(display_dispatch_belongs_here());
        assert!(
            !std::thread::spawn(display_dispatch_belongs_here)
                .join()
                .unwrap()
        );
        remember_display_dispatch_thread(false);
        assert!(
            std::thread::spawn(display_dispatch_belongs_here)
                .join()
                .unwrap()
        );
    }

    #[derive(Default)]
    struct FakeEngine {
        notices: std::collections::VecDeque<String>,
        watch: Option<unsafe extern "C" fn(*mut c_void, *const c_char)>,
        tasks: std::collections::VecDeque<(unsafe extern "C" fn(*mut c_void), *mut c_void)>,
    }

    thread_local! {
        static ENGINE: RefCell<FakeEngine> = RefCell::default();
    }

    fn deliver_notice() {
        let ready = ENGINE.with_borrow_mut(|engine| {
            let watch = engine.watch?;
            let notice = engine.notices.pop_front()?;
            engine.watch = None;
            Some((watch, notice))
        });
        if let Some((watch, notice)) = ready {
            let notice = CString::new(notice).unwrap();
            unsafe { watch(std::ptr::null_mut(), notice.as_ptr()) };
        }
    }

    unsafe extern "C" fn engine_call(
        verb: *const c_char,
        _args: *const c_char,
        _window: u64,
        reply: unsafe extern "C" fn(*mut c_void, *const c_char),
        _context: *mut c_void,
    ) {
        assert_eq!(unsafe { CStr::from_ptr(verb) }, c"wayland.watchPages");
        ENGINE.with_borrow_mut(|engine| engine.watch = Some(reply));
        deliver_notice();
    }

    unsafe extern "C" fn engine_post(
        _delay: u64,
        task: unsafe extern "C" fn(*mut c_void),
        context: *mut c_void,
    ) -> i32 {
        ENGINE.with_borrow_mut(|engine| engine.tasks.push_back((task, context)));
        ARDIA_ENGINE_OK
    }

    unsafe extern "C" fn no_watch(
        _fd: i32,
        _interest: u32,
        _ready: unsafe extern "C" fn(*mut c_void, i32, u32),
        _context: *mut c_void,
    ) -> u64 {
        0
    }

    unsafe extern "C" fn no_unwatch(_watch: u64) {}

    #[derive(Clone, Copy, Debug)]
    enum Step {
        PageCommits,
        PageCloses,
        PageOpensAtTheSameAddress,
        TaskRuns,
        FrameDraws,
    }

    const STEPS: [Step; 5] = [
        Step::PageCommits,
        Step::PageCloses,
        Step::PageOpensAtTheSameAddress,
        Step::TaskRuns,
        Step::FrameDraws,
    ];

    fn fake_table() -> Rc<TableLoop> {
        ENGINE.take();
        native_notices::stop_listening();
        NOTICE_WATCH_DUE.set(false);
        NOTICE_WATCH_RENEWING.set(false);
        REGISTRY.with_borrow_mut(|registry| registry.tasks.clear());
        let table = Rc::new(TableLoop {
            post_task: engine_post,
            watch_fd: no_watch,
            unwatch_fd: no_unwatch,
            wayland_display: Some(unsafe { HostWaylandDisplay::new(NonNull::dangling()) }),
            set_display_dispatch: None,
            host_call: Some(engine_call),
            detach_window: None,
            stopped: Cell::new(false),
            this: RefCell::new(Weak::new()),
        });
        *table.this.borrow_mut() = Rc::downgrade(&table);
        table
    }

    fn play(steps: &[Step]) {
        let table = fake_table();
        let held: Rc<Cell<Option<u32>>> = Rc::default();
        table.watch_native_views(Box::new({
            let held = held.clone();
            move |notice| {
                if matches!(notice, NativeViewNotice::Gone(_)) {
                    held.set(None);
                }
            }
        }));
        let mut page = Some(0);
        let mut opened = 0;
        for step in steps {
            match step {
                Step::PageCommits if page.is_some() => {
                    engine_notes(r#"{"page":"9","event":"committed","seq":"1"}"#);
                }
                Step::PageCloses if page.is_some() => {
                    page = None;
                    engine_notes(r#"{"page":"9","event":"gone"}"#);
                }
                Step::PageOpensAtTheSameAddress if page.is_none() => {
                    opened += 1;
                    page = Some(opened);
                }
                Step::TaskRuns => {
                    let task = ENGINE.with_borrow_mut(|engine| engine.tasks.pop_front());
                    if let Some((task, context)) = task {
                        unsafe { task(context) };
                    }
                }
                Step::FrameDraws => {
                    table.settle_native_view_notices();
                    assert!(
                        held.get().is_none() || held.get() == page,
                        "a frame used page {:?} while the engine had {page:?}: {steps:?}",
                        held.get()
                    );
                    held.set(page);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn no_order_of_commits_closes_tasks_and_frames_draws_a_page_the_engine_destroyed() {
        const LENGTH: u32 = 6;
        let choices = STEPS.len();
        for sequence in 0..choices.pow(LENGTH) {
            let steps: Vec<Step> = (0..LENGTH)
                .map(|at| STEPS[sequence / choices.pow(at) % choices])
                .collect();
            play(&steps);
        }
        fake_table();
    }

    fn engine_notes(notice: &str) {
        ENGINE.with_borrow_mut(|engine| engine.notices.push_back(notice.to_owned()));
        deliver_notice();
    }

    fn hear_everything(table: &TableLoop) -> Rc<RefCell<Vec<NativeViewNotice>>> {
        let heard: Rc<RefCell<Vec<NativeViewNotice>>> = Rc::default();
        table.watch_native_views(Box::new({
            let heard = heard.clone();
            move |notice| heard.borrow_mut().push(notice)
        }));
        heard
    }

    #[test]
    fn a_pointer_lock_is_heard_before_the_engine_goes_on_whatever_came_just_before() {
        const BEFORE: [&str; 6] = [
            r#"{"page":"9","event":"committed","seq":"1"}"#,
            r#"{"page":"9","event":"focused"}"#,
            r#"{"page":"8","event":"gone"}"#,
            r#"{"page":"9","event":"pointer_unlocked"}"#,
            r#"{"page":"9","event":"unknown"}"#,
            "a frame draws",
        ];
        const LENGTH: u32 = 4;
        for sequence in 0..BEFORE.len().pow(LENGTH) {
            let table = fake_table();
            let heard = hear_everything(&table);
            for at in 0..LENGTH {
                match BEFORE[sequence / BEFORE.len().pow(at) % BEFORE.len()] {
                    "a frame draws" => table.settle_native_view_notices(),
                    notice => engine_notes(notice),
                }
            }
            engine_notes(r#"{"page":"9","event":"pointer_locked"}"#);
            assert_eq!(
                heard.borrow().last(),
                Some(&NativeViewNotice::PointerLock(9, true)),
                "the engine asks the compositor for the lock as soon as this returns: {sequence}"
            );
            assert!(
                ENGINE.with_borrow(|engine| engine.watch.is_some() && engine.notices.is_empty()),
                "no notice waits in the engine: {sequence}"
            );
        }
        fake_table();
    }

    #[test]
    fn a_second_commit_in_one_turn_still_waits_for_the_next() {
        let table = fake_table();
        ENGINE.with_borrow_mut(|engine| {
            for seq in 1..=3 {
                engine.notices.push_back(format!(
                    r#"{{"page":"9","event":"committed","seq":"{seq}"}}"#
                ));
            }
        });
        let heard = hear_everything(&table);
        assert_eq!(*heard.borrow(), vec![NativeViewNotice::Committed(9, 1)]);
        run_tasks();
        assert_eq!(
            *heard.borrow(),
            vec![
                NativeViewNotice::Committed(9, 1),
                NativeViewNotice::Committed(9, 2),
                NativeViewNotice::Committed(9, 3),
            ]
        );
        engine_notes(r#"{"page":"9","event":"committed","seq":"4"}"#);
        assert_eq!(
            heard.borrow().last(),
            Some(&NativeViewNotice::Committed(9, 4)),
            "the first one of a turn is told at once"
        );
    }

    #[test]
    fn a_focus_that_arrives_while_a_frame_draws_reaches_gpui_after_it_and_in_order() {
        let table = fake_table();
        let heard = hear_everything(&table);
        engine_notes(r#"{"page":"9","event":"committed","seq":"1"}"#);
        run_tasks();
        heard.borrow_mut().clear();
        ENGINE.with_borrow_mut(|engine| {
            for notice in [
                r#"{"page":"8","event":"focused"}"#,
                r#"{"page":"7","event":"focused"}"#,
                r#"{"page":"8","event":"gone"}"#,
                r#"{"page":"7","event":"committed","seq":"2"}"#,
            ] {
                engine.notices.push_back(notice.to_owned());
            }
        });
        NOTICE_WATCH_DUE.set(true);
        table.settle_native_view_notices();
        assert_eq!(*heard.borrow(), vec![NativeViewNotice::Gone(8)]);
        run_tasks();
        assert_eq!(
            *heard.borrow(),
            vec![
                NativeViewNotice::Gone(8),
                NativeViewNotice::Focused(7),
                NativeViewNotice::Committed(7, 2),
            ]
        );
    }

    #[test]
    fn a_page_that_closes_inside_a_focus_callback_is_still_let_go_before_the_next_frame() {
        let table = fake_table();
        let heard: Rc<RefCell<Vec<NativeViewNotice>>> = Rc::default();
        table.watch_native_views(Box::new({
            let heard = heard.clone();
            move |notice| {
                heard.borrow_mut().push(notice);
                if matches!(notice, NativeViewNotice::Focused(7)) {
                    engine_notes(r#"{"page":"7","event":"gone"}"#);
                }
            }
        }));
        engine_notes(r#"{"page":"9","event":"committed","seq":"1"}"#);
        engine_notes(r#"{"page":"7","event":"focused"}"#);
        table.settle_native_view_notices();
        heard.borrow_mut().clear();
        native_notices::deliver_held();
        table.settle_native_view_notices();
        assert_eq!(
            *heard.borrow(),
            vec![NativeViewNotice::Focused(7), NativeViewNotice::Gone(7)]
        );
        run_tasks();
        assert!(
            ENGINE.with_borrow(|engine| engine.watch.is_some()),
            "the app keeps watching for the next notice"
        );
    }

    fn run_tasks() {
        while let Some((task, context)) = ENGINE.with_borrow_mut(|engine| engine.tasks.pop_front())
        {
            unsafe { task(context) };
        }
    }
}
