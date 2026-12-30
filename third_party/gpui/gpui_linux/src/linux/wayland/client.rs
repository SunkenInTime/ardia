use std::{
    cell::{Cell, RefCell, RefMut},
    fs::File,
    hash::Hash,
    os::{
        fd::{AsRawFd, BorrowedFd, FromRawFd as _, OwnedFd, RawFd},
        unix::net::UnixStream,
    },
    path::PathBuf,
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Context as _;
use ashpd::WindowIdentifier;
use calloop::{
    LoopHandle, RegistrationToken,
    ping::Ping,
    timer::{TimeoutAction, Timer},
};
use collections::HashMap;
use filedescriptor::Pipe;
use futures::channel::oneshot;
use gpui_util::ResultExt as _;
use http_client::Url;
use wayland_backend::client::ObjectId;
use wayland_backend::protocol::WEnum;
use wayland_client::event_created_child;
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_pointer::AxisSource;
use wayland_client::protocol::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_output, wl_region,
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop,
    protocol::{
        wl_buffer, wl_compositor, wl_keyboard, wl_pointer, wl_registry, wl_seat, wl_shm,
        wl_shm_pool, wl_subcompositor, wl_subsurface, wl_surface, wl_touch,
    },
};
use wayland_protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1, ext_background_effect_surface_v1,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_pinch_v1, zwp_pointer_gestures_v1,
};
use wayland_protocols::wp::primary_selection::zv1::client::zwp_primary_selection_offer_v1::{
    self, ZwpPrimarySelectionOfferV1,
};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1, zwp_primary_selection_device_v1,
    zwp_primary_selection_source_v1,
};
use wayland_protocols::wp::single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    ContentHint, ContentPurpose,
};
use wayland_protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};
use wayland_protocols::wp::viewporter::client::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};
use wayland_protocols::xdg::decoration::zv1::client::{
    zxdg_decoration_manager_v1, zxdg_toplevel_decoration_v1,
};
use wayland_protocols::xdg::shell::client::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};
use wayland_protocols::xdg::system_bell::v1::client::xdg_system_bell_v1;
use wayland_protocols::{
    wp::cursor_shape::v1::client::{wp_cursor_shape_device_v1, wp_cursor_shape_manager_v1},
    xdg::dialog::v1::client::xdg_wm_dialog_v1::{self, XdgWmDialogV1},
};
use wayland_protocols::{
    wp::fractional_scale::v1::client::{wp_fractional_scale_manager_v1, wp_fractional_scale_v1},
    xdg::dialog::v1::client::xdg_dialog_v1::XdgDialogV1,
};
use wayland_protocols_plasma::blur::client::{org_kde_kwin_blur, org_kde_kwin_blur_manager};
use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};
use xkbcommon::xkb::ffi::XKB_KEYMAP_FORMAT_TEXT_V1;
use xkbcommon::xkb::{self, KEYMAP_COMPILE_NO_FLAGS, Keycode};

use super::{
    display::{WaylandDisplay, refresh_interval_from_millihertz},
    window::{ImeInput, WaylandWindowStatePtr},
};

use crate::fast::click_count::ClickCount;
use crate::fast::held_pointer::{Enter, Entered, HeldPointer};
use crate::linux::external_drop::{DroppedPayload, TEXT_MIME_TYPES, URI_LIST};
use crate::linux::{
    LinuxCommon, LinuxKeyboardLayout, PIPE_READ_TIMEOUT, SCROLL_LINES, capslock_from_xkb,
    compose::Compose,
    cursor_style_to_icon_names, keystroke_from_xkb, keystroke_underlying_dead_key,
    modifiers_from_xkb, new_xkb_context, open_uri_internal, read_fd_up_to, reveal_path_internal,
    wayland::{
        clipboard::{Clipboard, DataOffer},
        cursor::Cursor,
        seats::{CurrentSeat, SeatChange, SeatDevices, Seats},
        serial::{ActivationContext, Serial, SerialKind, SerialTracker},
        to_shape,
        touches::Touches,
        window::WaylandWindow,
    },
    xdg_desktop_portal::{Event as XDPEvent, XDPEventSource},
};
use gpui::{
    AnyWindowHandle, Bounds, Capslock, CursorStyle, DevicePixels, ExternalDragPayload,
    FileDragPaths, FileDropEvent, ForegroundExecutor, GraphicalEnvironment, KeyDownEvent,
    KeyUpEvent, Keystroke, Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, NativeViewPointerEvent, NavigationDirection,
    Pixels, PlatformDisplay, PlatformFrameSignal, PlatformInput, PlatformKeyboardLayout,
    PlatformWindow, Point, ScrollDelta, ScrollEvent, ScrollSource, SharedString, Size, TouchPhase,
    WindowButtonLayout, WindowKind, WindowParams, point, px, size,
};
use gpui_wgpu::{CompositorGpuHint, GpuContext};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_dmabuf_feedback_v1, zwp_linux_dmabuf_v1,
};

/// Used to convert evdev scancode to xkb scancode
const MIN_KEYCODE: u32 = 8;

const UNKNOWN_KEYBOARD_LAYOUT_NAME: SharedString = SharedString::new_static("unknown");
const XDG_ACTIVATION_TOKEN_ENV_VAR: &str = "XDG_ACTIVATION_TOKEN";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ImeCursorRectangle {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl From<Bounds<Pixels>> for ImeCursorRectangle {
    fn from(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: bounds.origin.x.as_f32() as i32,
            y: bounds.origin.y.as_f32() as i32,
            width: bounds.size.width.as_f32() as i32,
            height: bounds.size.height.as_f32() as i32,
        }
    }
}

trait ImeCursorRectangleSink {
    fn set_ime_cursor_rectangle(&self, x: i32, y: i32, width: i32, height: i32);
    fn commit_ime_state(&self);
}

impl ImeCursorRectangleSink for zwp_text_input_v3::ZwpTextInputV3 {
    fn set_ime_cursor_rectangle(&self, x: i32, y: i32, width: i32, height: i32) {
        self.set_cursor_rectangle(x, y, width, height);
    }

    fn commit_ime_state(&self) {
        self.commit();
    }
}

fn set_ime_cursor_rectangle(
    text_input: &impl ImeCursorRectangleSink,
    cursor_rectangle: ImeCursorRectangle,
) {
    text_input.set_ime_cursor_rectangle(
        cursor_rectangle.x,
        cursor_rectangle.y,
        cursor_rectangle.width,
        cursor_rectangle.height,
    );
}

fn update_ime_cursor_rectangle(
    text_input: &impl ImeCursorRectangleSink,
    last_ime_cursor_rectangle: &mut Option<ImeCursorRectangle>,
    bounds: Bounds<Pixels>,
) {
    let cursor_rectangle = ImeCursorRectangle::from(bounds);
    if *last_ime_cursor_rectangle == Some(cursor_rectangle) {
        return;
    }

    *last_ime_cursor_rectangle = Some(cursor_rectangle);
    set_ime_cursor_rectangle(text_input, cursor_rectangle);
    text_input.commit_ime_state();
}

fn set_ime_cursor_rectangle_after_done(
    text_input: &impl ImeCursorRectangleSink,
    last_ime_cursor_rectangle: &mut Option<ImeCursorRectangle>,
    bounds: Bounds<Pixels>,
    should_commit: bool,
) {
    if should_commit {
        update_ime_cursor_rectangle(text_input, last_ime_cursor_rectangle, bounds);
    } else {
        set_ime_cursor_rectangle(text_input, ImeCursorRectangle::from(bounds));
    }
}

/// Pacing for retry ticks: a fixed 60Hz interval. Retries only occur for throttled or
/// failed-present frames, so matching the output's actual refresh rate wouldn't be observable.
pub(crate) const FRAME_RETRY_INTERVAL: Duration = Duration::from_micros(16_667);

pub(crate) fn take_startup_activation_token_from_environment() -> Option<String> {
    let token = std::env::var(XDG_ACTIVATION_TOKEN_ENV_VAR)
        .ok()
        .filter(|token| !token.is_empty());
    // Per the xdg-activation spec, so that programs we launch don't inherit the token.
    // SAFETY: `LinuxPlatform::new` calls this before it starts any threads.
    unsafe { std::env::remove_var(XDG_ACTIVATION_TOKEN_ENV_VAR) };
    token
}

/// Takes the Wayland connection that `WAYLAND_SOCKET` hands to this process, as libwayland does.
pub(crate) fn take_wayland_socket_from_environment() -> Option<UnixStream> {
    const WAYLAND_SOCKET_ENV_VAR: &str = "WAYLAND_SOCKET";
    let value = std::env::var_os(WAYLAND_SOCKET_ENV_VAR)?;
    // Removed so that programs we launch don't inherit it, as libwayland does.
    // SAFETY: `LinuxPlatform::new` calls this before it starts any threads.
    unsafe { std::env::remove_var(WAYLAND_SOCKET_ENV_VAR) };
    let Some(fd) = value
        .to_str()
        .and_then(|value| value.parse::<RawFd>().ok())
        .filter(|fd| *fd >= 0)
    else {
        log::error!("ignoring WAYLAND_SOCKET={value:?}, which is not a file descriptor");
        return None;
    };
    // SAFETY: the process that started us passes this descriptor for us to own. It is inherited
    // across exec, so mark it close-on-exec to keep it from programs we launch.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags == -1 || libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) == -1 {
            log::error!(
                "ignoring WAYLAND_SOCKET={fd}: {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        Some(UnixStream::from_raw_fd(fd))
    }
}

#[derive(Clone)]
pub struct Globals {
    pub qh: QueueHandle<WaylandClientStatePtr>,
    pub activation: Option<xdg_activation_v1::XdgActivationV1>,
    pub compositor: wl_compositor::WlCompositor,
    pub fast_subcompositor: Option<wayland_client::protocol::wl_subcompositor::WlSubcompositor>,
    pub cursor_shape_manager: Option<wp_cursor_shape_manager_v1::WpCursorShapeManagerV1>,
    pub data_device_manager: Option<wl_data_device_manager::WlDataDeviceManager>,
    pub primary_selection_manager:
        Option<zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1>,
    pub wm_base: xdg_wm_base::XdgWmBase,
    pub shm: wl_shm::WlShm,
    pub seat: CurrentSeat,
    pub viewporter: Option<wp_viewporter::WpViewporter>,
    pub single_pixel_buffer:
        Option<wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1>,
    pub subcompositor: Option<wl_subcompositor::WlSubcompositor>,
    pub dmabuf: Option<super::external_surface::DmabufGlobal>,
    pub fractional_scale_manager:
        Option<wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1>,
    pub decoration_manager: Option<zxdg_decoration_manager_v1::ZxdgDecorationManagerV1>,
    pub layer_shell: Option<zwlr_layer_shell_v1::ZwlrLayerShellV1>,
    pub kde_blur_manager: Option<org_kde_kwin_blur_manager::OrgKdeKwinBlurManager>,
    pub background_effects_manager:
        Option<ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1>,
    pub text_input_manager: Option<zwp_text_input_manager_v3::ZwpTextInputManagerV3>,
    pub gesture_manager: Option<zwp_pointer_gestures_v1::ZwpPointerGesturesV1>,
    pub dialog: Option<xdg_wm_dialog_v1::XdgWmDialogV1>,
    pub system_bell: Option<xdg_system_bell_v1::XdgSystemBellV1>,
    pub executor: ForegroundExecutor,
    pub frame_ping: Ping,
}

impl Globals {
    fn new(
        globals: GlobalList,
        executor: ForegroundExecutor,
        qh: QueueHandle<WaylandClientStatePtr>,
        seat: CurrentSeat,
        frame_ping: Ping,
    ) -> anyhow::Result<Self> {
        let dialog_v = XdgWmDialogV1::interface().version;
        Ok(Globals {
            activation: globals.bind(&qh, 1..=1, ()).ok(),
            compositor: globals
                .bind(
                    &qh,
                    wl_surface::REQ_SET_BUFFER_SCALE_SINCE
                        ..=wl_surface::EVT_PREFERRED_BUFFER_SCALE_SINCE,
                    (),
                )
                .context("Wayland compositor does not provide a compatible wl_compositor")?,
            cursor_shape_manager: globals.bind(&qh, 1..=1, ()).ok(),
            data_device_manager: globals
                .bind(
                    &qh,
                    WL_DATA_DEVICE_MANAGER_VERSION..=WL_DATA_DEVICE_MANAGER_VERSION,
                    (),
                )
                .ok(),
            primary_selection_manager: globals.bind(&qh, 1..=1, ()).ok(),
            shm: globals
                .bind(&qh, 1..=1, ())
                .context("Wayland compositor does not provide wl_shm")?,
            seat,
            // Accept any xdg_wm_base version up to 6, which added the `suspended`
            // toplevel state; older compositors bind at their own version.
            wm_base: globals
                .bind(&qh, 1..=6, ())
                .context("Wayland compositor does not provide xdg_wm_base")?,
            viewporter: globals.bind(&qh, 1..=1, ()).ok(),
            single_pixel_buffer: globals.bind(&qh, 1..=1, ()).ok(),
            subcompositor: globals.bind(&qh, 1..=1, ()).ok(),
            dmabuf: super::external_surface::DmabufGlobal::find(&globals),
            fast_subcompositor: globals.bind(&qh, 1..=1, ()).ok(),
            fractional_scale_manager: globals.bind(&qh, 1..=1, ()).ok(),
            decoration_manager: globals.bind(&qh, 1..=1, ()).ok(),
            layer_shell: globals.bind(&qh, 1..=5, ()).ok(),
            kde_blur_manager: globals.bind(&qh, 1..=1, ()).ok(),
            background_effects_manager: globals.bind(&qh, 1..=1, ()).ok(),
            text_input_manager: globals.bind(&qh, 1..=1, ()).ok(),
            gesture_manager: globals.bind(&qh, 1..=3, ()).ok(),
            dialog: globals.bind(&qh, dialog_v..=dialog_v, ()).ok(),
            system_bell: globals.bind(&qh, 1..=1, ()).ok(),
            executor,
            qh,
            frame_ping,
        })
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Hash)]
pub struct InProgressOutput {
    name: Option<String>,
    scale: Option<i32>,
    position: Option<Point<DevicePixels>>,
    size: Option<Size<DevicePixels>>,
    transform: Option<wl_output::Transform>,
    subpixel: Option<wl_output::Subpixel>,
    refresh_interval: Option<Duration>,
}

impl InProgressOutput {
    fn complete(&self) -> Option<Output> {
        if let Some((position, size)) = self.position.zip(self.size) {
            use wl_output::Transform;
            let size = match self.transform {
                Some(
                    Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270,
                ) => gpui::size(size.height, size.width),
                _ => size,
            };
            let scale = self.scale.unwrap_or(1);
            Some(Output {
                name: self.name.clone(),
                scale,
                bounds: Bounds::new(position, size),
                subpixel: self.subpixel,
                refresh_interval: self.refresh_interval,
            })
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct Output {
    pub name: Option<String>,
    pub scale: i32,
    pub bounds: Bounds<DevicePixels>,
    pub subpixel: Option<wl_output::Subpixel>,
    pub refresh_interval: Option<Duration>,
}

pub(crate) struct WaylandClientState {
    serial_tracker: SerialTracker,
    globals: Globals,
    pub gpu_context: GpuContext,
    pub compositor_gpu: Option<CompositorGpuHint>,
    seats: Seats<wl_seat::WlSeat>,
    selections_belong_to_host: bool,
    wl_pointer: Option<wl_pointer::WlPointer>,
    wl_touch: Option<wl_touch::WlTouch>,
    touches: Touches<ObjectId, WaylandWindowStatePtr>,
    lifting_touch: bool,
    pinch_gesture: Option<zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1>,
    pinch_scale: f32,
    wl_keyboard: Option<wl_keyboard::WlKeyboard>,
    cursor_shape_device: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    data_device: Option<wl_data_device::WlDataDevice>,
    primary_selection: Option<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1>,
    text_input: Option<zwp_text_input_v3::ZwpTextInputV3>,
    pre_edit_text: Option<String>,
    ime_pre_edit: Option<String>,
    composing: bool,
    last_ime_cursor_rectangle: Option<ImeCursorRectangle>,
    // Surface to Window mapping
    windows: HashMap<ObjectId, WaylandWindowStatePtr>,
    pub(crate) fast_composition_input_surfaces: crate::fast::composition::wayland::InputSurfaces,
    // Output to scale mapping
    outputs: HashMap<ObjectId, Output>,
    // Kept after each `done`, since outputs only resend the properties that
    // changed before the next one.
    in_progress_outputs: HashMap<ObjectId, InProgressOutput>,
    wl_outputs: HashMap<ObjectId, wl_output::WlOutput>,
    // Registry global names of the outputs, for `global_remove`.
    output_globals: HashMap<u32, ObjectId>,
    keyboard_layout: LinuxKeyboardLayout,
    keymap: WaylandKeymap,
    compose: Compose,
    drag: DragState,
    external_drag: Option<ExternalDrag>,
    click: ClickCount,
    repeat: KeyRepeat,
    fast_resent_keys: crate::fast::wayland_resent_keys::ResentKeys,
    pub modifiers: Modifiers,
    pub capslock: Capslock,
    axis_source: AxisSource,
    pub mouse_location: Option<Point<Pixels>>,
    continuous_scroll_delta: Option<Point<Pixels>>,
    discrete_scroll_delta: Option<Point<f32>>,
    fast_wheel: crate::fast::wayland_wheel::WheelScroll,
    fast_move_gate: crate::fast::window_move_gate::MoveGate,
    fast_move_press: Option<u32>,
    vertical_modifier: f32,
    horizontal_modifier: f32,
    scroll_event_received: bool,
    enter_token: Option<()>,
    button_pressed: Option<MouseButton>,
    held_pointer: HeldPointer,
    mouse_focused_window: Option<WaylandWindowStatePtr>,
    outside_drop: Option<OutsideDrop>,
    keyboard_focused_window: Option<WaylandWindowStatePtr>,
    pending_keyboard_leave: Option<WaylandWindowStatePtr>,
    last_active_window: Option<WaylandWindowStatePtr>,
    loop_handle: LoopHandle<'static, ()>,
    cursor_style: Option<CursorStyle>,
    cursor_hidden_window: Option<WaylandWindowStatePtr>,
    clipboard: Clipboard,
    data_offers: Vec<DataOffer<WlDataOffer>>,
    primary_data_offer: Option<DataOffer<ZwpPrimarySelectionOfferV1>>,
    cursor: Cursor,
    startup_activation_token: Option<String>,
    /// The environment this connection was made in, without its activation token.
    graphical_environment: GraphicalEnvironment,
    /// Long-lived sources this client registered on the loop, removed when it drops.
    registrations: Vec<RegistrationToken>,
    pub common: Rc<RefCell<LinuxCommon>>,
    ime_enabled: Option<bool>,
    text_input_entered: bool,
    text_input_entered_surface: Option<ObjectId>,
    ime_release_wait_generation: u64,
    ime_waiting_for_host_release: bool,
    keyboard_moved_in_batch: bool,
    host: Option<HostDisplay>,
    page_pointer: Option<super::PagePointer>,
}

type HostQueue = Rc<RefCell<wayland_client::EventQueue<WaylandClientStatePtr>>>;

pub(crate) struct HostDisplay {
    pub(crate) host: Rc<dyn crate::linux::HostLoop>,
    pub(crate) connection: Connection,
    queue: HostQueue,
    flush_retry: Rc<Cell<Option<crate::linux::HostWatch>>>,
}

fn dispatch_host_queue(queue: &HostQueue, client: &WaylandClientStatePtr) {
    let Ok(mut queue) = queue.try_borrow_mut() else {
        return;
    };
    client.set_keyboard_moved_in_batch(false);
    let mut dispatching = client.clone();
    queue.dispatch_pending(&mut dispatching).log_err();
    client.finish_input_batch();
    client.set_keyboard_moved_in_batch(false);
}

fn flush_would_block(error: &wayland_backend::client::WaylandError) -> bool {
    matches!(
        error,
        wayland_backend::client::WaylandError::Io(io)
            if io.kind() == std::io::ErrorKind::WouldBlock
    )
}

fn flush_host(
    host: &Rc<dyn crate::linux::HostLoop>,
    connection: &Connection,
    retry: &Rc<Cell<Option<crate::linux::HostWatch>>>,
) {
    match connection.flush() {
        Ok(()) => {}
        Err(error) if flush_would_block(&error) => arm_flush_retry(host, connection, retry),
        Err(error) => log::error!("flushing the shared Wayland display: {error}"),
    }
}

fn arm_flush_retry(
    host: &Rc<dyn crate::linux::HostLoop>,
    connection: &Connection,
    retry: &Rc<Cell<Option<crate::linux::HostWatch>>>,
) {
    if retry.get().is_some() {
        return;
    }
    let fd = connection.backend().poll_fd().as_raw_fd();
    let weak_host = Rc::downgrade(host);
    let callback_connection = connection.clone();
    let callback_retry = retry.clone();
    let watch = host.watch_fd(
        fd,
        crate::linux::FdInterest {
            readable: false,
            writable: true,
        },
        Box::new(move || {
            let Some(host) = weak_host.upgrade() else {
                return;
            };
            match callback_connection.flush() {
                Err(error) if flush_would_block(&error) => {}
                result => {
                    result.log_err();
                    if let Some(watch) = callback_retry.take() {
                        let unwatch_host = host.clone();
                        host.post_task(
                            Duration::ZERO,
                            Box::new(move || unwatch_host.unwatch(watch)),
                        );
                    }
                }
            }
        }),
    );
    match watch {
        Ok(watch) => retry.set(Some(watch)),
        Err(error) => log::error!("the host can't tell GPUI when Wayland is writable: {error:#}"),
    }
}

fn flush_state_host(state: &WaylandClientState) {
    if let Some(host) = &state.host {
        flush_host(&host.host, &host.connection, &host.flush_retry);
    }
}

pub(crate) fn ime_waits_for_host_turn(host_attached: bool) -> bool {
    host_attached
}

pub(crate) fn should_sync_ime_for_window(
    window_active: bool,
    page_has_keyboard: bool,
    waiting_for_host_release: bool,
    text_input_entered: bool,
) -> bool {
    window_active && !page_has_keyboard && !waiting_for_host_release && text_input_entered
}

fn text_input_leave_matches<T: PartialEq>(
    entered_surface: Option<&T>,
    leaving_surface: Option<&T>,
) -> bool {
    match (entered_surface, leaving_surface) {
        (Some(entered), Some(leaving)) => entered == leaving,
        _ => true,
    }
}

pub(crate) fn claims_key(
    page_has_keyboard: bool,
    window_has_pages: bool,
    pressed: bool,
    modifier: bool,
    used_before_page: bool,
    keyboard_moved_in_batch: bool,
) -> bool {
    if !pressed || modifier {
        return false;
    }
    if keyboard_moved_in_batch {
        return true;
    }
    if page_has_keyboard {
        used_before_page
    } else {
        window_has_pages
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RepeatTarget {
    Window,
    Page,
}

fn repeat_continues(
    target: RepeatTarget,
    same_press: bool,
    page_has_keyboard: bool,
    used_by_app: bool,
) -> bool {
    same_press
        && match target {
            RepeatTarget::Window => !page_has_keyboard,
            RepeatTarget::Page => page_has_keyboard && used_by_app,
        }
}

pub(crate) fn mapped_wayland_clients(maps: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in maps.lines() {
        let mut fields = line.split_whitespace();
        let (Some(_range), Some(_perms), Some(_offset), Some(_device), Some(inode)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        let path = fields.collect::<Vec<_>>().join(" ");
        let name = path.rsplit('/').next().unwrap_or_default();
        if inode == "0" || !name.starts_with("libwayland-client.so") {
            continue;
        }
        if !found.contains(&path) {
            found.push(path);
        }
    }
    found
}

fn load_wayland_client() -> anyhow::Result<()> {
    let handle = unsafe { libc::dlopen(c"libwayland-client.so.0".as_ptr(), libc::RTLD_NOW) };
    anyhow::ensure!(
        !handle.is_null(),
        "libwayland-client.so.0 can't be loaded, so the app can't share the engine's Wayland display"
    );
    Ok(())
}

pub(crate) fn ensure_one_wayland_client() -> anyhow::Result<()> {
    let maps = std::fs::read_to_string("/proc/self/maps")
        .context("reading /proc/self/maps to check which libwayland-client is loaded")?;
    let loaded = mapped_wayland_clients(&maps);
    anyhow::ensure!(
        loaded.len() <= 1,
        "more than one libwayland-client is loaded ({}), so the app can't share the engine's Wayland display",
        loaded.join(", ")
    );
    Ok(())
}

pub(crate) enum WaylandSourceKind {
    Socket(Option<UnixStream>),
    Host(
        Rc<dyn crate::linux::HostLoop>,
        crate::linux::HostWaylandDisplay,
    ),
}

struct DragState<DataOffer = wl_data_offer::WlDataOffer, Window = WaylandWindowStatePtr> {
    data_offer: Option<DataOffer>,
    window: Option<Window>,
    position: Point<Pixels>,
    uri_read_generation: u64,
    reading: bool,
    dropped: bool,
    kind: Option<&'static str>,
    accepted: bool,
    settling: Option<(DataOffer, bool)>,
}

impl<DataOffer, Window> DragState<DataOffer, Window> {
    fn begin_uri_read(&mut self, position: Point<Pixels>) -> u64 {
        self.position = position;
        self.invalidate_uri_read();
        self.reading = true;
        self.uri_read_generation
    }

    fn invalidate_uri_read(&mut self) {
        self.uri_read_generation = self.uri_read_generation.wrapping_add(1);
        self.reading = false;
        self.dropped = false;
    }

    fn is_uri_read_current(&self, generation: u64) -> bool {
        self.uri_read_generation == generation
    }
}

trait FileDragDataOffer {
    fn accept(&self, serial: u32, kind: Option<&str>);
    fn finish(&self);
    fn destroy(&self);
}

impl FileDragDataOffer for wl_data_offer::WlDataOffer {
    fn accept(&self, serial: u32, kind: Option<&str>) {
        wl_data_offer::WlDataOffer::accept(self, serial, kind.map(str::to_owned));
    }

    fn finish(&self) {
        wl_data_offer::WlDataOffer::finish(self);
    }

    fn destroy(&self) {
        wl_data_offer::WlDataOffer::destroy(self);
    }
}

impl<DataOffer, Window> DragState<DataOffer, Window>
where
    DataOffer: FileDragDataOffer + Clone,
    Window: Clone,
{
    fn handle_enter(
        &mut self,
        position: Point<Pixels>,
        data_offer: DataOffer,
    ) -> (u64, Option<(Window, PlatformInput)>) {
        self.dropped = false;
        let left = self.handle_leave();
        self.data_offer = Some(data_offer);
        (self.begin_uri_read(position), left)
    }

    fn wants(&mut self, serial: u32, kind: Option<&'static str>) {
        self.kind = kind;
        self.tell(serial, kind);
    }

    fn answer(&mut self, serial: u32, taken: bool) {
        let kind = self.kind.filter(|_| taken);
        if self.accepted != kind.is_some() {
            self.tell(serial, kind);
        }
    }

    fn tell(&mut self, serial: u32, kind: Option<&'static str>) {
        if let Some(data_offer) = &self.data_offer {
            data_offer.accept(serial, kind);
            self.accepted = kind.is_some();
        }
    }

    fn settle(&mut self, taken: bool) {
        if let Some((data_offer, accepted)) = self.settling.take() {
            if taken && accepted {
                data_offer.finish();
            }
            data_offer.destroy();
        }
    }

    fn handle_motion(&mut self, position: Point<Pixels>) -> Option<(Window, PlatformInput)> {
        self.position = position;
        let window = self.window.clone()?;
        Some((
            window,
            PlatformInput::FileDrop(FileDropEvent::Pending { position }),
        ))
    }

    fn handle_leave(&mut self) -> Option<(Window, PlatformInput)> {
        if self.dropped {
            return None;
        }
        self.invalidate_uri_read();
        if let Some(data_offer) = self.data_offer.take() {
            data_offer.destroy();
        }
        let window = self.window.take()?;
        Some((window, PlatformInput::FileDrop(FileDropEvent::Exited {})))
    }

    fn handle_drop(&mut self) -> Option<(Window, PlatformInput)> {
        if self.reading {
            self.dropped = true;
            return None;
        }
        self.invalidate_uri_read();
        let window = self.window.take()?;
        self.settling = Some((self.data_offer.take()?, self.accepted));
        Some((
            window,
            PlatformInput::FileDrop(FileDropEvent::Submit {
                position: self.position,
            }),
        ))
    }

    fn complete_uri_read(
        &mut self,
        generation: u64,
        window: Window,
        payload: Option<DroppedPayload>,
    ) -> Vec<(Window, PlatformInput)> {
        if !self.is_uri_read_current(generation) {
            return Vec::new();
        }
        self.reading = false;
        let dropped = std::mem::take(&mut self.dropped);
        let Some(payload) = payload else {
            if let Some(data_offer) = self.data_offer.take() {
                data_offer.destroy();
            }
            return Vec::new();
        };

        self.window = Some(window.clone());
        let entered = PlatformInput::FileDrop(payload.entered_at(self.position));
        let submitted = if dropped { self.handle_drop() } else { None };
        [Some((window, entered)), submitted]
            .into_iter()
            .flatten()
            .collect()
    }
}

fn ask_drag_window(
    client: &RefCell<WaylandClientState>,
    window: &WaylandWindowStatePtr,
    input: PlatformInput,
) {
    let PlatformInput::FileDrop(event) = input else {
        return;
    };
    let released = matches!(event, FileDropEvent::Submit { .. });
    let taken = window.takes_file_drop(event);
    let mut state = client.borrow_mut();
    if released {
        state.drag.settle(taken);
    } else {
        let serial = state.serial_tracker.get(SerialKind::DataDevice).as_raw();
        state.drag.answer(serial, taken);
    }
}

pub(crate) enum DataSourceKind {
    Clipboard(Arc<gpui::ClipboardItem>),
    Drag,
}

pub(crate) struct ExternalDrag {
    source: wl_data_source::WlDataSource,
    bytes: Vec<u8>,
    window: WaylandWindowStatePtr,
}

fn file_uri_list(paths: &FileDragPaths) -> String {
    paths
        .entries()
        .iter()
        .filter_map(|(path, _)| Url::from_file_path(path).ok())
        .fold(String::new(), |mut list, url| {
            list.push_str(url.as_str());
            list.push_str("\r\n");
            list
        })
}

fn note_raw_press(clicks: &mut ClickCount, over_gpui: bool, button_state: wl_pointer::ButtonState) {
    if !over_gpui && button_state == wl_pointer::ButtonState::Pressed {
        clicks.interrupt();
    }
}

pub(crate) struct KeyRepeat {
    characters_per_second: u32,
    delay: Duration,
    current_id: u64,
    current_keycode: Option<xkb::Keycode>,
    target: Option<RepeatTarget>,
}

impl KeyRepeat {
    fn key_event(&mut self, pressed: bool, keycode: xkb::Keycode) -> u64 {
        if pressed || self.current_keycode == Some(keycode) {
            self.end();
        }
        self.current_id
    }

    fn start(&mut self, id: u64, keycode: xkb::Keycode, target: RepeatTarget) -> bool {
        if self.current_id != id || self.characters_per_second == 0 {
            return false;
        }
        self.current_keycode = Some(keycode);
        self.target = Some(target);
        true
    }

    fn is_current(&self, id: u64, keycode: xkb::Keycode, target: RepeatTarget) -> bool {
        self.target == Some(target)
            && self.current_id == id
            && self.current_keycode == Some(keycode)
    }

    fn stop(&mut self) {
        if self.target.is_some() {
            self.end();
        }
    }

    fn keymap_replaced(&mut self) {
        self.end();
    }

    fn set_rate(&mut self, characters_per_second: u32, delay: Duration) {
        self.characters_per_second = characters_per_second;
        self.delay = delay;
        if characters_per_second == 0 {
            self.stop();
        }
    }

    fn end(&mut self) {
        self.current_id += 1;
        self.current_keycode = None;
        self.target = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EffectiveKeyboard {
    mods: xkb::ModMask,
    layout: xkb::LayoutIndex,
}

fn effective_keyboard(state: &xkb::State) -> EffectiveKeyboard {
    EffectiveKeyboard {
        mods: state.serialize_mods(xkb::STATE_MODS_EFFECTIVE),
        layout: state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE),
    }
}

fn keyboard_state_changed(old: EffectiveKeyboard, new: EffectiveKeyboard) -> bool {
    old.mods != new.mods || old.layout != new.layout
}

#[derive(Clone, Copy)]
struct KeyEventPlan {
    repeat_id: u64,
    keysym: xkb::Keysym,
    modifier: bool,
}

fn plan_key_event(
    repeat: &mut KeyRepeat,
    keymap_state: &xkb::State,
    key_state: wl_keyboard::KeyState,
    keycode: xkb::Keycode,
) -> KeyEventPlan {
    let keysym = keymap_state.key_get_one_sym(keycode);
    let modifier = keysym.is_modifier_key();
    let repeat_id = repeat.key_event(key_state == wl_keyboard::KeyState::Pressed, keycode);
    KeyEventPlan {
        repeat_id,
        keysym,
        modifier,
    }
}

fn update_keyboard_modifiers(
    keymap_state: &mut xkb::State,
    repeat: &mut KeyRepeat,
    depressed: xkb::ModMask,
    latched: xkb::ModMask,
    locked: xkb::ModMask,
    group: xkb::LayoutIndex,
) -> bool {
    let old_keyboard = effective_keyboard(keymap_state);
    keymap_state.update_mask(depressed, latched, locked, 0, 0, group);
    let new_keyboard = effective_keyboard(keymap_state);
    if keyboard_state_changed(old_keyboard, new_keyboard) {
        repeat.stop();
    }
    old_keyboard.layout != new_keyboard.layout
}

#[derive(Clone, Copy, Default)]
struct ModifierMask {
    depressed: xkb::ModMask,
    latched: xkb::ModMask,
    locked: xkb::ModMask,
    group: xkb::LayoutIndex,
}

#[derive(Default)]
struct WaylandKeymap {
    state: Option<xkb::State>,
    mask: Option<ModifierMask>,
}

impl WaylandKeymap {
    fn load(
        &mut self,
        format: WEnum<wl_keyboard::KeymapFormat>,
        fd: OwnedFd,
        size: u32,
        repeat: &mut KeyRepeat,
    ) -> anyhow::Result<()> {
        self.state = None;
        repeat.keymap_replaced();
        anyhow::ensure!(
            format == WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
            "received keymap format {format:?}, expected XkbV1"
        );
        let keymap = keymap_from_fd(&new_xkb_context()?, fd, size as usize)?;
        self.state = Some(xkb::State::new(&keymap));
        if let Some(mask) = self.mask {
            self.set_modifiers(mask, repeat);
        }
        Ok(())
    }

    fn held(&self) -> (Modifiers, Capslock) {
        self.state
            .as_ref()
            .map(|state| (modifiers_from_xkb(state), capslock_from_xkb(state)))
            .unwrap_or_default()
    }

    fn set_modifiers(&mut self, mask: ModifierMask, repeat: &mut KeyRepeat) -> bool {
        self.mask = Some(mask);
        self.state.as_mut().is_some_and(|state| {
            update_keyboard_modifiers(
                state,
                repeat,
                mask.depressed,
                mask.latched,
                mask.locked,
                mask.group,
            )
        })
    }
}

fn keymap_from_fd(context: &xkb::Context, fd: OwnedFd, size: usize) -> anyhow::Result<xkb::Keymap> {
    let file = File::from(fd);
    anyhow::ensure!(
        size > 0 && size as u64 <= file.metadata()?.len(),
        "invalid Wayland keymap size: {size}"
    );
    unsafe {
        xkb::Keymap::new_from_fd(
            context,
            file.into(),
            size,
            XKB_KEYMAP_FORMAT_TEXT_V1,
            KEYMAP_COMPILE_NO_FLAGS,
        )
    }
    .context("mapping the keymap")?
    .context("compiling the keymap")
}

fn schedule_repeat(
    host: Option<Rc<dyn crate::linux::HostLoop>>,
    loop_handle: &LoopHandle<'static, ()>,
    delay: Duration,
    interval: Duration,
    mut tick: Box<dyn FnMut() -> bool>,
) -> bool {
    if let Some(host) = host {
        post_repeating(host, delay, interval, tick);
        return true;
    }
    loop_handle
        .insert_source(
            Timer::from_duration(delay),
            move |event_timestamp, _metadata, _| {
                if tick() {
                    TimeoutAction::ToInstant(event_timestamp + interval)
                } else {
                    TimeoutAction::Drop
                }
            },
        )
        .is_ok()
}

fn schedule_once(
    host: Option<Rc<dyn crate::linux::HostLoop>>,
    loop_handle: &LoopHandle<'static, ()>,
    delay: Duration,
    fire: Box<dyn FnOnce(Instant)>,
) -> bool {
    if let Some(host) = host {
        let deadline = Instant::now() + delay;
        host.post_task(delay, Box::new(move || fire(deadline)));
        return true;
    }
    let mut fire = Some(fire);
    loop_handle
        .insert_source(Timer::from_duration(delay), move |deadline, _, _| {
            if let Some(fire) = fire.take() {
                fire(deadline);
            }
            TimeoutAction::Drop
        })
        .is_ok()
}

fn post_repeating(
    host: Rc<dyn crate::linux::HostLoop>,
    delay: Duration,
    interval: Duration,
    mut tick: Box<dyn FnMut() -> bool>,
) {
    let next_host = host.clone();
    host.post_task(
        delay,
        Box::new(move || {
            if tick() {
                post_repeating(next_host, interval, interval, tick);
            }
        }),
    );
}

pub(crate) enum PendingActivation {
    /// URI to open in the web browser.
    Uri(String),
    /// Path to open in the file explorer.
    Path(PathBuf),
    /// A window from ourselves to raise.
    Window(ObjectId),
}

impl WaylandClientState {
    fn release_keyboard(&mut self) {
        if let Some(text_input) = self.text_input.take() {
            text_input.destroy();
        }
        self.ime_pre_edit = None;
        self.composing = false;
        self.ime_enabled = None;
        self.text_input_entered = false;
        self.text_input_entered_surface = None;
        self.last_ime_cursor_rectangle = None;
        if let Some(keyboard) = self.wl_keyboard.take() {
            keyboard.release();
        }
        self.serial_tracker.update(SerialKind::InputMethod, 0);
        self.modifiers = Modifiers::default();
        self.keyboard_left();
    }

    fn keyboard_left(&mut self) {
        let left = self.keyboard_focused_window.take();
        self.enter_token.take();
        self.keymap.mask = None;
        self.repeat.current_id += 1;
        self.restore_cursor_after_hide();
        if left.is_some() {
            self.pending_keyboard_leave = left;
        }
    }

    fn release_pointer(&mut self) {
        if let Some(cursor_shape_device) = self.cursor_shape_device.take() {
            cursor_shape_device.destroy();
        }
        if let Some(pinch_gesture) = self.pinch_gesture.take() {
            pinch_gesture.destroy();
        }
        if let Some(pointer) = self.wl_pointer.take() {
            pointer.release();
        }
    }

    fn dragged_over_page(&mut self, local: Point<Pixels>) {
        let Some(page) = &mut self.page_pointer else {
            return;
        };
        page.moved(local);
        if let Some(position) = page.window_position() {
            self.mouse_location = Some(position);
        }
    }

    fn mouse_held(&self) -> bool {
        self.button_pressed.is_some() && self.mouse_focused_window.is_some()
    }

    fn reset_pointer_scroll(&mut self) {
        self.axis_source = AxisSource::Wheel;
        self.fast_wheel = Default::default();
        self.discrete_scroll_delta = None;
        self.continuous_scroll_delta = None;
        self.scroll_event_received = false;
    }

    fn scroll_axis(&self, axis: wl_pointer::Axis) -> wl_pointer::Axis {
        if self.modifiers.shift {
            wl_pointer::Axis::HorizontalScroll
        } else {
            axis
        }
    }

    fn floating_parent(&self) -> Option<WaylandWindowStatePtr> {
        crate::linux::toplevel_role::floating_parent(
            self.keyboard_focused_window.clone(),
            self.last_active_window.clone(),
            |window| window.is_floating() || window.toplevel().is_none(),
        )
    }

    fn consume_startup_activation_token(&mut self, surface: &wl_surface::WlSurface, focus: bool) {
        activate_launch_surface(
            &mut self.startup_activation_token,
            focus,
            self.globals.activation.as_ref(),
            surface,
        );
    }
}

fn activate_launch_surface(
    launch_token: &mut Option<String>,
    focus: bool,
    activation: Option<&xdg_activation_v1::XdgActivationV1>,
    surface: &wl_surface::WlSurface,
) {
    if let Some(token) = launch_token.take_if(|_| focus) {
        activate_surface(activation, token, surface);
    }
}

pub(super) fn activate_surface(
    activation: Option<&xdg_activation_v1::XdgActivationV1>,
    token: String,
    surface: &wl_surface::WlSurface,
) {
    if let Some(activation) = activation {
        activation.activate(token, surface);
    }
}

/// This struct is required to conform to Rust's orphan rules, so we can dispatch on the state but hand the
/// window to GPUI.
#[derive(Clone)]
pub struct WaylandClientStatePtr(Weak<RefCell<WaylandClientState>>);

#[cfg(test)]
impl WaylandClientStatePtr {
    pub(super) fn disconnected() -> Self {
        Self(Weak::new())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowMoveStart {
    Deferred,
    Now(Option<u32>),
}

impl WaylandClientStatePtr {
    pub(crate) fn floating_parent_for(
        &self,
        floating: &WaylandWindowStatePtr,
    ) -> Option<WaylandWindowStatePtr> {
        let client = self.0.upgrade()?;
        let state = client.borrow();
        state
            .floating_parent()
            .filter(|parent| !parent.ptr_eq(floating))
    }

    pub fn get_client(&self) -> Rc<RefCell<WaylandClientState>> {
        self.0
            .upgrade()
            .expect("The pointer should always be valid when dispatching in wayland")
    }

    /// Reports that the outputs may have changed. The client state and
    /// `LinuxCommon` must not be borrowed, since GPUI reads the displays while
    /// handling it.
    fn report_displays_changed(&self) {
        let common = self.get_client().borrow().common.clone();
        let callback = common.borrow_mut().callbacks.displays_changed.take();
        if let Some(mut callback) = callback {
            callback();
            common
                .borrow_mut()
                .callbacks
                .displays_changed
                .get_or_insert(callback);
        }
    }

    /// Returns the client, or `None` if it was dropped, for example by a switch to headless mode.
    pub fn try_get_client(&self) -> Option<Rc<RefCell<WaylandClientState>>> {
        self.0.upgrade()
    }

    /// The only output, when exactly one is connected.
    pub fn sole_output(&self) -> Option<(ObjectId, Output)> {
        let client = self.try_get_client()?;
        let state = client.try_borrow().ok()?;
        let mut outputs = state.outputs.iter();
        let (id, output) = outputs.next()?;
        if outputs.next().is_some() {
            return None;
        }
        Some((id.clone(), output.clone()))
    }

    pub fn dispatch_scheduled_frames(&self) {
        let Some(client) = self.0.upgrade() else {
            return;
        };
        // Release the client borrow before ticking: the tick re-enters GPUI, which can
        // borrow the client again (e.g. IME updates).
        let windows = client
            .borrow()
            .windows
            .values()
            .cloned()
            .collect::<Vec<WaylandWindowStatePtr>>();
        for window in windows {
            window.scheduled_frame_fired();
        }
    }

    /// Queue a retry tick for `surface_id` one refresh interval from now. An immediate
    /// retry would spin against the frame-rate throttle that deferred the draw in the
    /// first place.
    pub fn schedule_frame_retry(&self, surface_id: &ObjectId, delay: Duration) {
        let client = self.get_client();
        let state = client.borrow();
        let host = state.host.as_ref().map(|host| host.host.clone());
        let loop_handle = state.loop_handle.clone();
        drop(state);
        let surface_id = surface_id.clone();
        let this = self.clone();
        let fire = Box::new(move |deadline: Instant| {
            let Some(client) = this.0.upgrade() else {
                return;
            };
            let window = get_window(&mut client.borrow_mut(), &surface_id);
            if let Some(window) = window {
                window.retry_timer_fired(deadline);
            }
        });
        if !schedule_once(host, &loop_handle, delay, fire) {
            log::error!("Failed to schedule frame retry");
        }
    }

    pub fn get_serial(&self, kind: SerialKind) -> Serial {
        self.0.upgrade().unwrap().borrow().serial_tracker.get(kind)
    }

    pub(crate) fn held_window_move_press(&self) -> Option<u32> {
        let client = self.0.upgrade()?;
        let mut state = client.borrow_mut();
        state.fast_move_gate.released();
        state.fast_move_press
    }

    pub(crate) fn window_move_start(&self) -> WindowMoveStart {
        let Some(client) = self.0.upgrade() else {
            return WindowMoveStart::Now(None);
        };
        let mut state = client.borrow_mut();
        if state.lifting_touch {
            return WindowMoveStart::Deferred;
        }
        match state.fast_move_gate.request() {
            crate::fast::window_move_gate::MoveRequest::Armed => WindowMoveStart::Deferred,
            crate::fast::window_move_gate::MoveRequest::Now => {
                WindowMoveStart::Now(state.fast_move_press)
            }
        }
    }

    pub(crate) fn lifting_touch(&self) -> bool {
        self.0
            .upgrade()
            .is_some_and(|client| client.borrow().lifting_touch)
    }

    pub fn activation_context(&self) -> Option<ActivationContext> {
        self.0
            .upgrade()?
            .borrow()
            .serial_tracker
            .activation_context()
    }

    pub fn start_tab_drag(
        &self,
        surface: &wl_surface::WlSurface,
    ) -> Option<oneshot::Receiver<Option<gpui::PointerTarget>>> {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        let origin = state.fast_composition_input_surfaces.focused.clone()?;
        if state.button_pressed != Some(MouseButton::Left)
            || crate::fast::composition::wayland::get_pointer_window(&mut state, &origin)?.surface()
                != *surface
        {
            return None;
        }
        let host = state.host.as_ref()?.host.clone();
        let serial = state.serial_tracker.get(SerialKind::MousePress).as_raw();
        drop(state);
        let (send, receive) = oneshot::channel();
        let weak = self.0.clone();
        let finish = Box::new(move |surface: u64, x: f32, y: f32| {
            let Some(client) = weak.upgrade() else { return };
            let mut state = client.borrow_mut();
            if surface == 0 {
                let Some(host) = &state.host else { return };
                let sync = host.connection.display().sync(&state.globals.qh, DropSync);
                state.outside_drop = Some(OutsideDrop { sync, send });
                flush_state_host(&state);
                return;
            }
            let position = point(px(x), px(y));
            if let Some((window, position)) = tab_target(&state, surface as usize, position) {
                let _ = send.send(window.pointer_target(position));
            }
        });
        host.start_tab_drag(
            surface.id().as_ptr() as usize as u64,
            origin.as_ptr() as usize as u64,
            serial,
            finish,
        )
        .then_some(receive)
    }

    pub fn can_start_external_drag(&self) -> bool {
        self.0.upgrade().is_some_and(|client| {
            let state = client.borrow();
            state.globals.data_device_manager.is_some() && state.data_device.is_some()
        })
    }

    pub fn start_external_drag(
        &self,
        surface: &wl_surface::WlSurface,
        payload: &ExternalDragPayload,
    ) -> bool {
        let client = self.get_client();
        let mut state = client.borrow_mut();

        let Some(window) = get_window(&mut state, &surface.id()) else {
            return false;
        };

        let (Some(data_device_manager), Some(data_device)) = (
            state.globals.data_device_manager.as_ref(),
            state.data_device.as_ref(),
        ) else {
            return false;
        };

        let ExternalDragPayload::Files(paths) = payload else {
            return false;
        };
        let uri_list = file_uri_list(paths);
        if uri_list.is_empty() {
            return false;
        }

        let serial = state.serial_tracker.get(SerialKind::MousePress);
        let source =
            data_device_manager.create_data_source(&state.globals.qh, DataSourceKind::Drag);
        source.offer(URI_LIST.to_string());
        source.set_actions(DndAction::Copy | DndAction::Move);
        data_device.start_drag(Some(&source), surface, None, serial.as_raw());

        state.external_drag = Some(ExternalDrag {
            source,
            bytes: uri_list.into_bytes(),
            window,
        });
        true
    }

    pub fn enable_ime(&self) {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        state.ime_enabled = Some(true);
        state.last_ime_cursor_rectangle = None;
        let Some(text_input) = state.text_input.take() else {
            return;
        };

        text_input.enable();
        text_input.set_content_type(ContentHint::None, ContentPurpose::Normal);
        let mut cursor_rectangle = None;
        if let Some(window) = state.keyboard_focused_window.clone() {
            drop(state);
            if let Some(area) = window.get_ime_area() {
                let area = ImeCursorRectangle::from(area);
                set_ime_cursor_rectangle(&text_input, area);
                cursor_rectangle = Some(area);
            }
            state = client.borrow_mut();
        }
        text_input.commit();
        state.last_ime_cursor_rectangle = cursor_rectangle;
        state.text_input = Some(text_input);
        flush_state_host(&state);
    }

    pub fn disable_ime(&self) {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        let was_enabled = state.ime_enabled == Some(true);
        state.ime_enabled = Some(false);
        state.composing = false;
        if was_enabled && let Some(text_input) = &state.text_input {
            text_input.disable();
            text_input.commit();
            flush_state_host(&state);
        }
    }

    pub(crate) fn native_view_took_keyboard(&self) {
        let Some(client) = self.0.upgrade() else {
            return;
        };
        let Ok(mut state) = client.try_borrow_mut() else {
            return;
        };
        state.ime_release_wait_generation = state.ime_release_wait_generation.wrapping_add(1);
        state.ime_waiting_for_host_release = false;
        state.repeat.current_id += 1;
        state.repeat.current_keycode = None;
        if let Some(compose) = state.compose.loaded() {
            compose.reset();
        }
        state.pre_edit_text = None;
        state.ime_pre_edit = None;
        state.composing = false;
        if state.ime_enabled == Some(true) {
            state.ime_enabled = Some(false);
            if let Some(text_input) = &state.text_input {
                text_input.disable();
                text_input.commit();
                flush_state_host(&state);
            }
        }
    }

    pub(crate) fn set_keyboard_moved_in_batch(&self, moved: bool) {
        if let Some(client) = self.0.upgrade()
            && let Ok(mut state) = client.try_borrow_mut()
        {
            state.keyboard_moved_in_batch = moved;
        }
    }

    fn start_key_repeat(
        &self,
        id: u64,
        keycode: xkb::Keycode,
        target: RepeatTarget,
        keystroke: Keystroke,
    ) {
        let Some(client) = self.0.upgrade() else {
            return;
        };
        let mut state = client.borrow_mut();
        if !state.repeat.start(id, keycode, target) {
            return;
        }
        let interval = Duration::from_secs(1) / state.repeat.characters_per_second;
        let delay = state.repeat.delay;
        let host = state.host.as_ref().map(|host| host.host.clone());
        let loop_handle = state.loop_handle.clone();
        drop(state);
        let held = KeyDownEvent {
            keystroke,
            is_held: true,
            prefer_character_input: false,
        };
        let this = self.clone();
        let tick = Box::new(move || this.repeat_key_once(id, keycode, target, &held));
        if !schedule_repeat(host, &loop_handle, delay, interval, tick)
            && let Ok(mut state) = client.try_borrow_mut()
        {
            state.repeat.stop();
        }
    }

    fn repeat_key_once(
        &self,
        id: u64,
        keycode: xkb::Keycode,
        target: RepeatTarget,
        held: &KeyDownEvent,
    ) -> bool {
        let Some(client) = self.0.upgrade() else {
            return false;
        };
        let Ok(state) = client.try_borrow() else {
            return true;
        };
        let same_press = state.repeat.is_current(id, keycode, target);
        let window = state.keyboard_focused_window.clone();
        let key = gpui::NativeKey {
            code: keycode.raw(),
            modifiers: state.modifiers,
            layout: 0,
            repeat: true,
        };
        drop(state);
        let Some(window) = window else {
            return false;
        };
        if !repeat_continues(target, same_press, window.native_keyboard(), true) {
            return false;
        }
        let used = match target {
            RepeatTarget::Page => window.offer_key_before_native_view(held.clone()),
            RepeatTarget::Window => {
                gpui::with_native_key(key, || {
                    window.handle_input(PlatformInput::KeyDown(held.clone()));
                });
                true
            }
        };
        let still_same_press = client
            .try_borrow()
            .is_ok_and(|state| state.repeat.is_current(id, keycode, target));
        repeat_continues(target, still_same_press, window.native_keyboard(), used)
    }

    fn keyboard_moved_in_batch(&self) -> bool {
        self.0
            .upgrade()
            .and_then(|client| {
                client
                    .try_borrow()
                    .ok()
                    .map(|state| state.keyboard_moved_in_batch)
            })
            .unwrap_or(false)
    }

    fn host_loop_for_ime(&self) -> Option<Rc<dyn crate::linux::HostLoop>> {
        self.0.upgrade().and_then(|client| {
            client
                .try_borrow()
                .ok()
                .and_then(|state| state.host.as_ref().map(|host| host.host.clone()))
        })
    }

    pub(crate) fn native_view_gave_back_keyboard(&self) {
        let host = self.host_loop_for_ime();
        if ime_waits_for_host_turn(host.is_some())
            && let Some(host) = host
        {
            let generation = self.0.upgrade().and_then(|client| {
                client.try_borrow_mut().ok().map(|mut state| {
                    state.ime_release_wait_generation =
                        state.ime_release_wait_generation.wrapping_add(1);
                    state.ime_waiting_for_host_release = true;
                    state.ime_release_wait_generation
                })
            });
            let Some(generation) = generation else {
                return;
            };
            let client = self.clone();
            host.post_task(
                Duration::ZERO,
                Box::new(move || client.finish_ime_host_release_wait(generation)),
            );
            return;
        }
        self.sync_ime_for_focused_window();
    }

    fn finish_ime_host_release_wait(&self, generation: u64) {
        let matched = self
            .0
            .upgrade()
            .and_then(|client| {
                client.try_borrow_mut().ok().map(|mut state| {
                    if state.ime_release_wait_generation != generation {
                        return false;
                    }
                    state.ime_waiting_for_host_release = false;
                    true
                })
            })
            .unwrap_or(false);
        if matched {
            self.sync_ime_for_focused_window();
        }
    }

    fn sync_ime_for_focused_window(&self) {
        let window = self.0.upgrade().and_then(|client| {
            client
                .try_borrow()
                .ok()
                .and_then(|state| state.keyboard_focused_window.clone())
        });
        if let Some(window) = window {
            window.update_ime_enabled();
        }
    }

    fn follow_current_seat(&self, qh: &QueueHandle<Self>) {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        let current = state.seats.current().cloned();
        if state.globals.seat.replace(current.clone()) == current {
            return;
        }
        state.serial_tracker = SerialTracker::new();
        if state.selections_belong_to_host {
            return;
        }
        if let Some(data_device) = state.data_device.take() {
            data_device.release();
        }
        if let Some(primary_selection) = state.primary_selection.take() {
            primary_selection.destroy();
        }
        for offer in std::mem::take(&mut state.data_offers) {
            offer.inner.destroy();
        }
        if let Some(offer) = state.primary_data_offer.take() {
            offer.inner.destroy();
        }
        state.clipboard.set_offer(None);
        state.clipboard.set_primary_offer(None);
        if let Some(seat) = current {
            (state.data_device, state.primary_selection) = seat_selection_devices(
                false,
                state.globals.data_device_manager.as_ref(),
                state.globals.primary_selection_manager.as_ref(),
                &seat,
                qh,
            );
        }
    }

    fn apply_seat_change(&self, change: SeatChange<wl_seat::WlSeat>, qh: &QueueHandle<Self>) {
        let client = self.get_client();
        if change.release.keyboard {
            client.borrow_mut().release_keyboard();
        }
        if change.release.pointer {
            self.pointer_left();
            client.borrow_mut().release_pointer();
        }
        if change.release.touch {
            self.cancel_touches();
            if let Some(touch) = client.borrow_mut().wl_touch.take() {
                touch.release();
            }
        }
        self.follow_current_seat(qh);
        let mut state = client.borrow_mut();
        if let Some(seat) = change.keyboard_from {
            state.text_input = state
                .globals
                .text_input_manager
                .as_ref()
                .map(|manager| manager.get_text_input(&seat, qh, ()));
            state.wl_keyboard = Some(seat.get_keyboard(qh, ()));
        }
        if let Some(seat) = change.pointer_from {
            let pointer = seat.get_pointer(qh, ());
            state.cursor_shape_device = state
                .globals
                .cursor_shape_manager
                .as_ref()
                .map(|manager| manager.get_pointer(&pointer, qh, ()));
            state.pinch_gesture = state
                .globals
                .gesture_manager
                .as_ref()
                .map(|manager| manager.get_pinch_gesture(&pointer, qh, ()));
            state.reset_pointer_scroll();
            state.wl_pointer = Some(pointer);
        }
        if let Some(seat) = change.touch_from {
            state.wl_touch = Some(seat.get_touch(qh, ()));
        }
    }

    fn cancel_touches(&self) {
        let touches = self.get_client().borrow_mut().touches.take_all();
        for touch in touches {
            touch
                .window
                .handle_input(touch.input(TouchPhase::Cancelled));
        }
    }

    fn settle_before_press(&self, pressed: &WaylandWindowStatePtr) {
        if !pressed.native_keyboard() {
            pressed.cancel_native_activation();
        }
        let client = self.get_client();
        let mut state = client.borrow_mut();
        let Some(window) = state.keyboard_focused_window.clone() else {
            return;
        };
        if state.composing && state.text_input.is_some() {
            drop(state);
            self.disable_ime();
            self.enable_ime();
            window.handle_ime(ImeInput::UnmarkText);
        } else if let (Some(text), Some(compose)) =
            (state.pre_edit_text.take(), state.compose.loaded())
        {
            compose.reset();
            drop(state);
            window.handle_ime(ImeInput::InsertText(text));
        }
    }

    fn pointer_left(&self) {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        state.reset_pointer_scroll();
        let page_window = state
            .page_pointer
            .take()
            .and_then(|page| get_window(&mut state, &page.views.parent_surface()));
        state.fast_move_gate.released();
        state.fast_move_press = None;
        let Some(window) = state.mouse_focused_window.take() else {
            drop(state);
            if let Some(window) = page_window {
                window.handle_input(PlatformInput::NativeViewPointer(
                    NativeViewPointerEvent::default(),
                ));
            }
            return;
        };
        let exited = MouseExitEvent {
            position: state.mouse_location.take().unwrap_or_default(),
            pressed_button: state.button_pressed.take(),
            modifiers: state.modifiers,
        };
        state.cursor_hidden_window = None;
        state.held_pointer = HeldPointer::default();
        drop(state);
        window.keep_pointer(false);
        window.handle_input(PlatformInput::MouseExited(exited));
        window.set_hovered(false);
    }

    fn pointer_left_surface(&self) {
        let client = self.get_client();
        let exits = {
            let mut state = client.borrow_mut();
            let held = state.mouse_held();
            state.held_pointer.left(held)
        };
        if exits {
            self.pointer_left();
        }
    }

    fn pointer_entered(&self, surface: &ObjectId, local: Point<Pixels>) -> Enter {
        let client = self.get_client();
        let step = {
            let mut state = client.borrow_mut();
            let dragging = state.mouse_focused_window.clone();
            let is_dragging = |window: Option<WaylandWindowStatePtr>| {
                window
                    .zip(dragging.as_ref())
                    .is_some_and(|(window, dragging)| window.ptr_eq(dragging))
            };
            let page = super::PagePointer::entered(surface, local);
            let entered = if is_dragging(crate::fast::composition::wayland::get_pointer_window(
                &mut state, surface,
            )) {
                Entered::SameWindow
            } else if is_dragging(
                page.as_ref()
                    .and_then(|page| get_window(&mut state, &page.views.parent_surface())),
            ) {
                Entered::ItsPage
            } else {
                Entered::Elsewhere
            };
            let step = state.held_pointer.entered(entered);
            if step == Enter::WaitOverPage {
                state.page_pointer = page;
                state.dragged_over_page(local);
            }
            step
        };
        match step {
            Enter::ExitThenFresh => self.pointer_left(),
            Enter::Fresh => {
                let window = client.borrow().mouse_focused_window.clone();
                if let Some(window) = window {
                    window.keep_pointer(false);
                }
            }
            Enter::KeepDragging | Enter::WaitOverPage => {}
        }
        step
    }

    fn released_over_page(&self) {
        let client = self.get_client();
        let page = client.borrow_mut().page_pointer.take();
        self.pointer_left();
        let mut state = client.borrow_mut();
        let window = page
            .as_ref()
            .and_then(|page| get_window(&mut state, &page.views.parent_surface()));
        let hovered = page.as_ref().map(|page| gpui::HoveredPage::View(page.id));
        state.page_pointer = page;
        drop(state);
        if let Some(window) = window {
            window.handle_input(PlatformInput::NativeViewPointer(NativeViewPointerEvent {
                page: hovered,
            }));
        }
    }

    pub(crate) fn finish_input_batch(&self) {
        let Some(client) = self.0.upgrade() else {
            return;
        };
        if client
            .try_borrow_mut()
            .is_ok_and(|mut state| state.held_pointer.batch_ended())
        {
            self.pointer_left();
        }
        let leaving = {
            let Ok(mut state) = client.try_borrow_mut() else {
                return;
            };
            state.fast_resent_keys.batch_ended();
            let Some(window) = state.pending_keyboard_leave.take() else {
                return;
            };
            if let Some(compose) = state.compose.loaded() {
                compose.reset();
            }
            state.pre_edit_text.take();
            window
        };
        leaving.handle_ime(ImeInput::DeleteText);
        leaving.set_focused(false);
    }

    pub(crate) fn ime_waiting_for_host_release(&self) -> bool {
        self.0
            .upgrade()
            .and_then(|client| {
                client
                    .try_borrow()
                    .ok()
                    .map(|state| state.ime_waiting_for_host_release)
            })
            .unwrap_or(false)
    }

    pub(crate) fn text_input_entered(&self) -> bool {
        self.0
            .upgrade()
            .and_then(|client| {
                client
                    .try_borrow()
                    .ok()
                    .map(|state| state.text_input_entered)
            })
            .unwrap_or(false)
    }

    pub fn ime_enabled(&self) -> Option<bool> {
        let client = self.get_client();
        client.borrow().ime_enabled
    }

    pub fn update_ime_position(&self, bounds: Bounds<Pixels>) {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        if state.pre_edit_text.is_some()
            || state.ime_enabled != Some(true)
            || state.ime_waiting_for_host_release
        {
            return;
        }
        let Some(text_input) = state.text_input.clone() else {
            return;
        };
        let before = state.last_ime_cursor_rectangle;
        update_ime_cursor_rectangle(&text_input, &mut state.last_ime_cursor_rectangle, bounds);
        if state.last_ime_cursor_rectangle != before {
            flush_state_host(&state);
        }
    }

    fn handle_modifiers_changed(&self) {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        let (modifiers, capslock) = state.keymap.held();
        state.modifiers = modifiers;
        state.capslock = capslock;
        let input = PlatformInput::ModifiersChanged(ModifiersChangedEvent {
            modifiers,
            capslock,
        });
        let focused_window = state.keyboard_focused_window.clone();
        drop(state);
        if let Some(focused_window) = focused_window {
            focused_window.handle_input(input);
            log::debug!(target: "gpui_wayland_keyboard", "focused keyboard received modifiers");
        }
    }

    pub fn handle_keyboard_layout_change(&self) {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        let changed = if let Some(keymap_state) = &state.keymap.state {
            let layout_idx = keymap_state.serialize_layout(xkbcommon::xkb::STATE_LAYOUT_EFFECTIVE);
            let keymap = keymap_state.get_keymap();
            let layout_name = keymap.layout_get_name(layout_idx);
            let refreshed = LinuxKeyboardLayout::from_keymap(&keymap, layout_idx);
            let changed = layout_name != state.keyboard_layout.name()
                || refreshed.shifted_symbols() != state.keyboard_layout.shifted_symbols();
            if changed {
                state.keyboard_layout = refreshed;
            }
            changed
        } else {
            let changed = &UNKNOWN_KEYBOARD_LAYOUT_NAME != state.keyboard_layout.name();
            if changed {
                state.keyboard_layout = LinuxKeyboardLayout::new(UNKNOWN_KEYBOARD_LAYOUT_NAME);
            }
            changed
        };

        let callback = changed
            .then(|| {
                state
                    .common
                    .borrow_mut()
                    .callbacks
                    .keyboard_layout_change
                    .take()
            })
            .flatten();
        if let Some(mut callback) = callback {
            drop(state);
            callback();
            state = client.borrow_mut();
            state.common.borrow_mut().callbacks.keyboard_layout_change = Some(callback);
        }
    }

    pub fn drop_window(&self, surface_id: &ObjectId) {
        let client = self.get_client();
        let mut state = client.borrow_mut();
        let closed_window = state.windows.remove(surface_id).unwrap();
        crate::fast::composition::wayland::forget_input_surfaces(&mut state, &closed_window);
        state
            .touches
            .forget_window(|window| window.ptr_eq(&closed_window));
        if let Some(window) = state.mouse_focused_window.take()
            && !window.ptr_eq(&closed_window)
        {
            state.mouse_focused_window = Some(window);
        }
        if let Some(window) = state.keyboard_focused_window.take()
            && !window.ptr_eq(&closed_window)
        {
            state.keyboard_focused_window = Some(window);
        }
        if let Some(window) = state.cursor_hidden_window.take()
            && !window.ptr_eq(&closed_window)
        {
            state.cursor_hidden_window = Some(window);
        }
        if let Some(window) = state.last_active_window.take()
            && !window.ptr_eq(&closed_window)
        {
            state.last_active_window = Some(window);
        }
        drop(state);
        crate::fast::popup_host::wayland::window_closed(&closed_window);
    }
}

impl WaylandClientState {
    fn hide_cursor_until_mouse_moves(&mut self) {
        if self.cursor_hidden_window.is_some() {
            return;
        }
        let Some(focused_window) = self.mouse_focused_window.clone() else {
            // No surface to apply the hidden cursor to.
            return;
        };
        let Some(wl_pointer) = self.wl_pointer.clone() else {
            // Seat lost its pointer capability; nothing to hide.
            return;
        };
        let serial = self.serial_tracker.get(SerialKind::MouseEnter);
        wl_pointer.set_cursor(serial.as_raw(), None, 0, 0);
        self.cursor_hidden_window = Some(focused_window);
    }

    fn restore_cursor_after_hide(&mut self) {
        if self.cursor_hidden_window.take().is_none() {
            return;
        }
        let Some(style) = self.cursor_style else {
            return;
        };
        let serial = self.serial_tracker.get(SerialKind::MouseEnter);
        if let Some(cursor_shape_device) = &self.cursor_shape_device {
            cursor_shape_device.set_shape(serial.as_raw(), to_shape(style));
            return;
        }
        let Some(focused_window) = self.mouse_focused_window.clone() else {
            log::warn!(
                "wayland: no focused surface to restore cursor style {:?} after hide; cursor may stay invisible",
                style
            );
            return;
        };
        let Some(wl_pointer) = self.wl_pointer.clone() else {
            log::warn!(
                "wayland: no wl_pointer to restore cursor style {:?} after hide; cursor may stay invisible",
                style
            );
            return;
        };
        let scale = focused_window.primary_output_scale();
        self.cursor.set_icon(
            &wl_pointer,
            serial.as_raw(),
            cursor_style_to_icon_names(style),
            scale,
        );
    }
}

/// A connection to the Wayland compositor.
///
/// Not `Clone`: dropping it tears down the connection and its event-loop sources.
pub struct WaylandConnection(Rc<RefCell<WaylandClientState>>);

impl Drop for WaylandConnection {
    fn drop(&mut self) {
        let (loop_handle, registrations, host) = {
            let mut state = self.0.borrow_mut();
            (
                state.loop_handle.clone(),
                std::mem::take(&mut state.registrations),
                state.host.take(),
            )
        };
        if let Some(host) = host {
            if let Some(watch) = host.flush_retry.take() {
                host.host.unwatch(watch);
            }
            super::set_attached_host(None);
            host.host.set_display_dispatch(None);
        }
        for token in registrations {
            loop_handle.remove(token);
        }

        let mut state = self.0.borrow_mut();
        state.windows.clear();
        let gpu_context = state.gpu_context.clone();

        if let Some(wl_pointer) = &state.wl_pointer {
            wl_pointer.release();
        }
        if let Some(wl_touch) = &state.wl_touch {
            wl_touch.release();
        }
        if let Some(cursor_shape_device) = &state.cursor_shape_device {
            cursor_shape_device.destroy();
        }
        if let Some(data_device) = &state.data_device {
            data_device.release();
        }
        if let Some(text_input) = &state.text_input {
            text_input.destroy();
        }
        drop(state);
        if let Ok(mut slot) = gpu_context.try_borrow_mut() {
            *slot = None;
        }
    }
}

impl Drop for WaylandClientState {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.gpu_context.try_borrow_mut() {
            *slot = None;
        }
    }
}

const WL_DATA_DEVICE_MANAGER_VERSION: u32 = 3;

/// Returns the path of the socket that `WAYLAND_DISPLAY` names, as libwayland resolves it.
fn wayland_socket_path(environment: &GraphicalEnvironment) -> anyhow::Result<PathBuf> {
    let display = environment
        .wayland_display
        .as_ref()
        .filter(|display| !display.is_empty())
        .context("WAYLAND_DISPLAY is not set")?;
    let display = PathBuf::from(display);
    let socket_path = if display.is_absolute() {
        display
    } else {
        let runtime_directory = environment
            .xdg_runtime_dir
            .as_ref()
            .filter(|directory| !directory.is_empty())
            .context("XDG_RUNTIME_DIR is not set")?;
        PathBuf::from(runtime_directory).join(display)
    };
    Ok(socket_path)
}

fn wl_seat_version(version: u32) -> anyhow::Result<u32> {
    // We rely on the wl_pointer.frame event
    const WL_SEAT_MIN_VERSION: u32 = 5;
    const WL_SEAT_MAX_VERSION: u32 = 9;

    if version < WL_SEAT_MIN_VERSION {
        anyhow::bail!(
            "wl_seat below required version: {} < {}",
            version,
            WL_SEAT_MIN_VERSION
        );
    }

    Ok(version.clamp(WL_SEAT_MIN_VERSION, WL_SEAT_MAX_VERSION))
}

fn wl_output_version(version: u32) -> anyhow::Result<u32> {
    const WL_OUTPUT_MIN_VERSION: u32 = 2;
    const WL_OUTPUT_MAX_VERSION: u32 = 4;

    if version < WL_OUTPUT_MIN_VERSION {
        anyhow::bail!(
            "wl_output below required version: {} < {}",
            version,
            WL_OUTPUT_MIN_VERSION
        );
    }

    Ok(version.clamp(WL_OUTPUT_MIN_VERSION, WL_OUTPUT_MAX_VERSION))
}

type SeatSelectionDevices = (
    Option<wl_data_device::WlDataDevice>,
    Option<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1>,
);

fn seat_selection_devices(
    shares_host_display: bool,
    data_device_manager: Option<&wl_data_device_manager::WlDataDeviceManager>,
    primary_selection_manager: Option<
        &zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1,
    >,
    seat: &wl_seat::WlSeat,
    qh: &QueueHandle<WaylandClientStatePtr>,
) -> SeatSelectionDevices {
    if shares_host_display {
        return (None, None);
    }
    (
        data_device_manager.map(|manager| manager.get_data_device(seat, qh, ())),
        primary_selection_manager.map(|manager| manager.get_device(seat, qh, ())),
    )
}

fn write_clipboard_through_host(
    host: &dyn crate::linux::HostLoop,
    item: &gpui::ClipboardItem,
    done: Box<dyn FnOnce(bool)>,
) -> bool {
    for entry in item.entries() {
        if let gpui::ClipboardEntry::Image(image) = entry
            && image.format == gpui::ImageFormat::Png
        {
            return host.write_clipboard_image(
                image.format.mime_type(),
                &image.bytes,
                item.text(),
                done,
            );
        }
    }
    let Some(text) = item.text() else {
        done(false);
        return false;
    };
    host.write_clipboard_text(text, done)
}

impl WaylandConnection {
    /// Connects to the Wayland compositor `environment` names, or through `inherited_socket` when
    /// given, and registers its event sources on `handle`.
    ///
    /// Dropping the connection removes its sources, leaving the loop and `common` usable without
    /// Wayland.
    pub(crate) fn attach(
        handle: LoopHandle<'static, ()>,
        common: Rc<RefCell<LinuxCommon>>,
        environment: &GraphicalEnvironment,
        source: WaylandSourceKind,
        activation_token: Option<String>,
    ) -> anyhow::Result<Self> {
        let (conn, host) = match source {
            WaylandSourceKind::Host(host, display) => {
                load_wayland_client()?;
                ensure_one_wayland_client()?;
                let backend = unsafe {
                    wayland_backend::client::Backend::from_foreign_display(display.as_ptr().cast())
                };
                (Connection::from_backend(backend), Some(host))
            }
            WaylandSourceKind::Socket(inherited_socket) => {
                let stream = match inherited_socket {
                    Some(stream) => stream,
                    None => {
                        let socket_path = wayland_socket_path(environment)?;
                        UnixStream::connect(&socket_path).with_context(|| {
                            format!(
                                "failed to connect to Wayland compositor at {}",
                                socket_path.display()
                            )
                        })?
                    }
                };
                (
                    Connection::from_socket(stream)
                        .context("failed to connect to Wayland compositor")?,
                    None,
                )
            }
        };
        let (globals, mut event_queue) = registry_queue_init::<WaylandClientStatePtr>(&conn)
            .context("failed to initialize Wayland registry")?;
        let qh = event_queue.handle();

        let mut seats = Seats::default();
        #[allow(clippy::mutable_key_type)]
        let mut in_progress_outputs = HashMap::default();
        #[allow(clippy::mutable_key_type)]
        let mut wl_outputs: HashMap<ObjectId, wl_output::WlOutput> = HashMap::default();
        let mut output_globals: HashMap<u32, ObjectId> = HashMap::default();
        globals.contents().with_list(|list| -> anyhow::Result<()> {
            for global in list {
                match &global.interface[..] {
                    "wl_seat" => {
                        let Ok(version) = wl_seat_version(global.version) else {
                            log::error!("ignoring wl_seat below the required version");
                            continue;
                        };
                        seats.add(
                            global.name,
                            globals.registry().bind::<wl_seat::WlSeat, _, _>(
                                global.name,
                                version,
                                &qh,
                                (),
                            ),
                        );
                    }
                    "wl_output" => {
                        let output = globals.registry().bind::<wl_output::WlOutput, _, _>(
                            global.name,
                            wl_output_version(global.version)?,
                            &qh,
                            (),
                        );
                        in_progress_outputs.insert(output.id(), InProgressOutput::default());
                        output_globals.insert(global.name, output.id());
                        wl_outputs.insert(output.id(), output);
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;

        let compositor_gpu = detect_compositor_gpu();
        let gpu_context = Rc::new(RefCell::new(None));

        let (frame_ping, frame_ping_source) =
            calloop::ping::make_ping().context("failed to create Wayland frame ping")?;
        let seat = seats
            .current()
            .cloned()
            .context("Wayland compositor does not provide wl_seat")?;
        let foreground_executor = common.borrow().foreground_executor.clone();
        let background_executor = common.borrow().background_executor.clone();
        let globals = Globals::new(
            globals,
            foreground_executor,
            qh.clone(),
            CurrentSeat::new(Some(seat.clone())),
            frame_ping,
        )
        .context("failed to bind required Wayland globals")?;
        if host.is_some() {
            anyhow::ensure!(
                globals.subcompositor.is_some(),
                "the compositor has no wl_subcompositor, so pages can't be placed in the app's windows"
            );
            anyhow::ensure!(
                globals.viewporter.is_some(),
                "the compositor has no wp_viewporter, so pages can't be clipped to the app's layout"
            );
        }

        let (data_device, primary_selection) = seat_selection_devices(
            host.is_some(),
            globals.data_device_manager.as_ref(),
            globals.primary_selection_manager.as_ref(),
            &seat,
            &qh,
        );

        let cursor = Cursor::new(&conn, &globals, 24);

        let state = Rc::new(RefCell::new(WaylandClientState {
            serial_tracker: SerialTracker::new(),
            globals,
            gpu_context,
            compositor_gpu,
            seats,
            selections_belong_to_host: host.is_some(),
            wl_pointer: None,
            wl_touch: None,
            touches: Touches::new(),
            lifting_touch: false,
            wl_keyboard: None,
            pinch_gesture: None,
            pinch_scale: 1.0,
            cursor_shape_device: None,
            data_device,
            primary_selection,
            text_input: None,
            pre_edit_text: None,
            ime_pre_edit: None,
            composing: false,
            last_ime_cursor_rectangle: None,
            outputs: HashMap::default(),
            in_progress_outputs,
            output_globals,
            wl_outputs,
            windows: HashMap::default(),
            fast_composition_input_surfaces:
                crate::fast::composition::wayland::InputSurfaces::default(),
            common,
            keyboard_layout: LinuxKeyboardLayout::new(UNKNOWN_KEYBOARD_LAYOUT_NAME),
            keymap: WaylandKeymap::default(),
            compose: Compose::load_and_follow_edits(),
            drag: DragState {
                data_offer: None,
                window: None,
                position: Point::default(),
                uri_read_generation: 0,
                reading: false,
                dropped: false,
                kind: None,
                accepted: false,
                settling: None,
            },
            external_drag: None,
            click: ClickCount::new(Instant::now()),
            repeat: KeyRepeat {
                characters_per_second: 16,
                delay: Duration::from_millis(500),
                current_id: 0,
                current_keycode: None,
                target: None,
            },
            fast_resent_keys: Default::default(),
            modifiers: Modifiers {
                shift: false,
                control: false,
                alt: false,
                function: false,
                platform: false,
            },
            capslock: Capslock { on: false },
            scroll_event_received: false,
            axis_source: AxisSource::Wheel,
            mouse_location: None,
            continuous_scroll_delta: None,
            discrete_scroll_delta: None,
            fast_wheel: Default::default(),
            fast_move_gate: Default::default(),
            fast_move_press: None,
            vertical_modifier: -1.0,
            horizontal_modifier: -1.0,
            button_pressed: None,
            held_pointer: HeldPointer::default(),
            mouse_focused_window: None,
            outside_drop: None,
            keyboard_focused_window: None,
            pending_keyboard_leave: None,
            last_active_window: None,
            loop_handle: handle.clone(),
            enter_token: None,
            cursor_style: None,
            cursor_hidden_window: None,
            clipboard: Clipboard::new(conn.clone(), handle.clone()),
            data_offers: Vec::new(),
            primary_data_offer: None,
            cursor,
            startup_activation_token: activation_token,
            graphical_environment: GraphicalEnvironment {
                activation_token: None,
                ..environment.clone()
            },
            registrations: Vec::new(),
            ime_enabled: None,
            text_input_entered: false,
            text_input_entered_surface: None,
            ime_release_wait_generation: 0,
            ime_waiting_for_host_release: false,
            keyboard_moved_in_batch: false,
            host: None,
            page_pointer: None,
        }));

        // From here on, `Drop` removes whatever was registered if a later step fails.
        let client = Self(state);
        let pointer = WaylandClientStatePtr(Rc::downgrade(&client.0));

        client.register_source(
            handle.insert_source(frame_ping_source, {
                let client = pointer.clone();
                move |_, _, _| client.dispatch_scheduled_frames()
            }),
            "failed to register Wayland frame source",
        )?;

        client.register_source(
            handle.insert_source(XDPEventSource::new(&background_executor), {
                let client = pointer.clone();
                move |event, _, _| match event {
                    XDPEvent::WindowAppearance(appearance) => {
                        if let Some(client) = client.0.upgrade() {
                            let mut client = client.borrow_mut();

                            client.common.borrow_mut().appearance = appearance;

                            for window in client.windows.values_mut() {
                                window.set_appearance(appearance);
                            }
                        }
                    }
                    XDPEvent::ButtonLayout(layout_str) => {
                        if let Some(client) = client.0.upgrade() {
                            let layout = WindowButtonLayout::parse(&layout_str)
                                .log_err()
                                .unwrap_or_else(WindowButtonLayout::linux_default);
                            let mut client = client.borrow_mut();
                            client.common.borrow_mut().button_layout = layout;

                            for window in client.windows.values_mut() {
                                window.set_button_layout();
                            }
                        }
                    }
                    XDPEvent::CursorTheme(theme) => {
                        if let Some(client) = client.0.upgrade() {
                            let mut client = client.borrow_mut();
                            client.cursor.set_theme(theme);
                        }
                    }
                    XDPEvent::CursorSize(size) => {
                        if let Some(client) = client.0.upgrade() {
                            let mut client = client.borrow_mut();
                            client.cursor.set_size(size);
                        }
                    }
                    XDPEvent::TextScaleFactor(scale) => {
                        if let Some(client) = client.0.upgrade() {
                            let common = client.borrow().common.clone();
                            let callback = {
                                let mut common = common.borrow_mut();
                                if common.text_scale_factor == scale {
                                    None
                                } else {
                                    common.text_scale_factor = scale;
                                    common.callbacks.text_scale_factor_change.take()
                                }
                            };
                            if let Some(mut callback) = callback {
                                callback();
                                let mut common = common.borrow_mut();
                                if common.callbacks.text_scale_factor_change.is_none() {
                                    common.callbacks.text_scale_factor_change = Some(callback);
                                }
                            }
                        }
                    }
                }
            }),
            "failed to register desktop portal source",
        )?;

        // Receive the outputs' descriptions now, so displays are known before
        // the app's first windows open.
        let mut pointer = pointer;
        event_queue
            .roundtrip(&mut pointer)
            .context("failed to receive initial Wayland state")
            .log_err();
        pointer.finish_input_batch();

        if let Some(host) = host {
            let queue: HostQueue = Rc::new(RefCell::new(event_queue));
            let flush_retry = Rc::new(Cell::new(None));
            host.set_display_dispatch(Some(main_loop_turn_around({
                let queue = queue.clone();
                let client = pointer.clone();
                let host = Rc::downgrade(&host);
                let connection = conn.clone();
                let flush_retry = flush_retry.clone();
                move || {
                    dispatch_host_queue(&queue, &client);
                    if let Some(host) = host.upgrade() {
                        flush_host(&host, &connection, &flush_retry);
                    }
                }
            })));
            super::set_attached_host(Some(host.clone()));
            client.0.borrow_mut().host = Some(HostDisplay {
                host,
                connection: conn,
                queue,
                flush_retry,
            });
            return Ok(client);
        }

        client.register_source(
            crate::fast::wayland_connection::insert_source(
                &handle,
                conn,
                event_queue,
                pointer,
                |client| client.finish_input_batch(),
            ),
            "failed to register Wayland connection source",
        )?;

        Ok(client)
    }

    fn register_source<E: std::fmt::Display>(
        &self,
        result: Result<RegistrationToken, E>,
        description: &str,
    ) -> anyhow::Result<()> {
        let token = result.map_err(|error| anyhow::anyhow!("{description}: {error}"))?;
        self.0.borrow_mut().registrations.push(token);
        Ok(())
    }

    pub(crate) fn flush_host_display(&self) {
        let host = self.0.try_borrow().ok().and_then(|state| {
            state.host.as_ref().map(|host| {
                (
                    host.host.clone(),
                    host.connection.clone(),
                    host.queue.clone(),
                    host.flush_retry.clone(),
                )
            })
        });
        let Some((host, connection, queue, flush_retry)) = host else {
            return;
        };
        let client = WaylandClientStatePtr(Rc::downgrade(&self.0));
        dispatch_host_queue(&queue, &client);
        flush_host(&host, &connection, &flush_retry);
    }

    pub(crate) fn trim_memory(&self) {
        if let Ok(state) = self.0.try_borrow() {
            for window in state.windows.values() {
                window.trim_memory();
            }
        }
    }

    pub(crate) fn has_windows(&self) -> bool {
        !self.0.borrow().windows.is_empty()
    }

    pub(crate) fn graphical_environment(&self) -> GraphicalEnvironment {
        self.0.borrow().graphical_environment.clone()
    }
}

impl WaylandConnection {
    pub(crate) fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(self.0.borrow().keyboard_layout.clone())
    }

    pub(crate) fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        self.0
            .borrow()
            .outputs
            .iter()
            .map(|(id, output)| {
                Rc::new(WaylandDisplay {
                    id: id.clone(),
                    name: output.name.clone(),
                    bounds: output.bounds.to_pixels(output.scale as f32),
                    refresh_interval: output.refresh_interval,
                }) as Rc<dyn PlatformDisplay>
            })
            .collect()
    }

    pub(crate) fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        None
    }

    pub(crate) fn pointer_position(&self) -> Option<(gpui::DisplayId, Point<Pixels>)> {
        None
    }

    #[cfg(feature = "screen-capture")]
    pub(crate) fn is_screen_capture_supported(&self) -> bool {
        true
    }

    #[cfg(feature = "screen-capture")]
    pub(crate) fn screen_capture_sources(
        &self,
    ) -> futures::channel::oneshot::Receiver<anyhow::Result<Vec<Rc<dyn gpui::ScreenCaptureSource>>>>
    {
        // TODO: Get screen capture working on wayland. Be sure to try window resizing as that may
        // be tricky.
        //
        // start_scap_default_target_source()
        let (sources_tx, sources_rx) = futures::channel::oneshot::channel();
        sources_tx
            .send(Err(anyhow::anyhow!(
                "Wayland screen capture not yet implemented."
            )))
            .ok();
        sources_rx
    }

    pub(crate) fn open_window(
        &self,
        handle: AnyWindowHandle,
        params: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        let mut state = self.0.borrow_mut();

        // Popups name their parent explicitly. Other kinds are parented to the focused window.
        let (parent, popup_grab) = match &params.kind {
            WindowKind::AnchoredPopup(options) => {
                let parent = state
                    .windows
                    .values()
                    .find(|window| window.handle() == options.parent)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("popup parent window not found"))?;
                // A popup grab must reference a press event or the compositor declines it and
                // immediately dismisses the popup, so use the most recent press serial, or no
                // grab before any press.
                let popup_grab = options.grab.then(|| {
                    let serial = state
                        .serial_tracker
                        .get(SerialKind::MousePress)
                        .as_raw()
                        .max(state.serial_tracker.get(SerialKind::KeyPress).as_raw());
                    (serial != 0)
                        .then(|| state.globals.seat.get().map(|seat| (serial, seat)))
                        .flatten()
                });
                (Some(parent), popup_grab.flatten())
            }
            kind => (
                crate::linux::toplevel_role::opening_parent(
                    crate::linux::toplevel_role::ToplevelRole::of(kind),
                    state.keyboard_focused_window.clone(),
                    state.last_active_window.clone(),
                    |window| window.is_floating() || window.toplevel().is_none(),
                ),
                None,
            ),
        };

        let target_output = params.display_id.and_then(|display_id| {
            let target_protocol_id: u64 = display_id.into();
            state
                .wl_outputs
                .iter()
                .find(|(id, _)| id.protocol_id() as u64 == target_protocol_id)
                .map(|(_, output)| output.clone())
        });

        let appearance = state.common.borrow().appearance;
        let compositor_gpu = state.compositor_gpu.take();

        let focus = params.focus && params.show;
        let (window, surface_id) = WaylandWindow::new(
            handle,
            state.globals.clone(),
            state.gpu_context.clone(),
            compositor_gpu,
            WaylandClientStatePtr(Rc::downgrade(&self.0)),
            params,
            appearance,
            parent,
            popup_grab,
            target_output,
        )?;

        if window.0.toplevel().is_some() {
            state.consume_startup_activation_token(&window.0.surface(), focus);
        }
        state.windows.insert(surface_id, window.0.clone());

        Ok(Box::new(window))
    }

    pub(crate) fn set_cursor_style(&self, style: CursorStyle) {
        let mut state = self.0.borrow_mut();

        let need_update = state.cursor_style != Some(style)
            && (state.mouse_focused_window.is_none()
                || state
                    .mouse_focused_window
                    .as_ref()
                    .is_some_and(|w| !w.is_blocked()));

        if !need_update {
            return;
        }

        state.cursor_style = Some(style);

        // Don't clobber the invisible cursor; restore reads back from `cursor_style`.
        if state.cursor_hidden_window.is_some() {
            return;
        }

        let serial = state.serial_tracker.get(SerialKind::MouseEnter);
        if let Some(cursor_shape_device) = &state.cursor_shape_device {
            cursor_shape_device.set_shape(serial.as_raw(), to_shape(style));
        } else if let Some(focused_window) = &state.mouse_focused_window {
            // cursor-shape-v1 isn't supported, set the cursor using a surface.
            let wl_pointer = state
                .wl_pointer
                .clone()
                .expect("window is focused by pointer");
            let scale = focused_window.primary_output_scale();
            state.cursor.set_icon(
                &wl_pointer,
                serial.as_raw(),
                cursor_style_to_icon_names(style),
                scale,
            );
        }
    }

    pub(crate) fn hide_cursor_until_mouse_moves(&self) {
        self.0.borrow_mut().hide_cursor_until_mouse_moves();
    }

    pub(crate) fn is_cursor_visible(&self) -> bool {
        self.0.borrow().cursor_hidden_window.is_none()
    }

    pub(crate) fn open_uri(&self, uri: &str) {
        let state = self.0.borrow();
        if let (Some(activation), Some(context)) = (
            state.globals.activation.clone(),
            state.serial_tracker.activation_context(),
        ) {
            let token = activation
                .get_activation_token(&state.globals.qh, PendingActivation::Uri(uri.to_string()));
            if let Some(seat) = state.globals.seat.get() {
                token.set_serial(context.serial.as_raw(), &seat);
            }
            token.set_surface(&context.requesting_surface);
            token.commit();
        } else {
            let executor = state.common.borrow().background_executor.clone();
            open_uri_internal(executor, uri, None, state.graphical_environment.clone());
        }
    }

    pub(crate) fn reveal_path(&self, path: PathBuf) {
        let state = self.0.borrow();
        if let (Some(activation), Some(context)) = (
            state.globals.activation.clone(),
            state.serial_tracker.activation_context(),
        ) {
            let token =
                activation.get_activation_token(&state.globals.qh, PendingActivation::Path(path));
            if let Some(seat) = state.globals.seat.get() {
                token.set_serial(context.serial.as_raw(), &seat);
            }
            token.set_surface(&context.requesting_surface);
            token.commit();
        } else {
            let executor = state.common.borrow().background_executor.clone();
            reveal_path_internal(executor, path, None, state.graphical_environment.clone());
        }
    }

    pub(crate) fn write_to_primary(&self, item: gpui::ClipboardItem) {
        let mut state = self.0.borrow_mut();
        let (Some(primary_selection_manager), Some(primary_selection)) = (
            state.globals.primary_selection_manager.clone(),
            state.primary_selection.clone(),
        ) else {
            return;
        };
        if state.mouse_focused_window.is_some() || state.keyboard_focused_window.is_some() {
            state.clipboard.set_primary(item);
            let Some(serial) = state.serial_tracker.selection_serial() else {
                log::warn!(
                    "Skipping Wayland primary selection ownership request because no keyboard or pointer press serial has been received"
                );
                return;
            };
            let data_source = primary_selection_manager.create_source(&state.globals.qh, ());
            for mime_type in TEXT_MIME_TYPES {
                data_source.offer(mime_type.to_string());
            }
            data_source.offer(state.clipboard.self_mime());
            primary_selection.set_selection(Some(&data_source), serial.as_raw());
        }
    }

    pub(crate) fn write_to_clipboard(&self, item: gpui::ClipboardItem) -> bool {
        self.write_to_clipboard_with_result(item, Box::new(|_| {}))
    }

    pub(crate) fn write_to_clipboard_with_result(
        &self,
        item: gpui::ClipboardItem,
        done: Box<dyn FnOnce(bool)>,
    ) -> bool {
        let host = self.0.borrow().host.as_ref().map(|host| host.host.clone());
        if let Some(host) = host {
            return write_clipboard_through_host(host.as_ref(), &item, done);
        }
        let written = self.write_to_data_device(item);
        done(written);
        written
    }

    fn write_to_data_device(&self, item: gpui::ClipboardItem) -> bool {
        let mut state = self.0.borrow_mut();
        let (Some(data_device_manager), Some(data_device)) = (
            state.globals.data_device_manager.clone(),
            state.data_device.clone(),
        ) else {
            return false;
        };
        let focused =
            state.mouse_focused_window.is_some() || state.keyboard_focused_window.is_some();
        if focused {
            let mime_types = Clipboard::mime_types(&item);
            let item = state.clipboard.set(item);
            let Some(serial) = state.serial_tracker.selection_serial() else {
                log::warn!(
                    "Skipping Wayland clipboard ownership request because no keyboard or pointer press serial has been received"
                );
                return false;
            };
            let data_source = data_device_manager
                .create_data_source(&state.globals.qh, DataSourceKind::Clipboard(item));
            for mime_type in mime_types {
                data_source.offer(mime_type);
            }
            data_source.offer(state.clipboard.self_mime());
            data_device.set_selection(Some(&data_source), serial.as_raw());
        }
        focused
    }

    pub(crate) fn write_concealed_to_clipboard(&self, text: String, copied: Box<dyn FnOnce(bool)>) {
        let host = self.0.borrow().host.as_ref().map(|host| host.host.clone());
        match host {
            Some(host) => host.write_concealed_clipboard_text(text, copied),
            None => copied(false),
        }
    }

    pub(crate) fn read_from_primary(&self) -> Option<gpui::ClipboardItem> {
        self.0.borrow_mut().clipboard.read_primary()
    }

    pub(crate) fn read_from_clipboard(&self) -> Option<gpui::ClipboardItem> {
        self.0.borrow_mut().clipboard.read()
    }

    pub(crate) fn active_window(&self) -> Option<AnyWindowHandle> {
        self.0
            .borrow_mut()
            .keyboard_focused_window
            .as_ref()
            .map(|window| window.handle())
    }

    pub(crate) fn window_stack(&self) -> Option<Vec<AnyWindowHandle>> {
        None
    }

    pub(crate) fn compositor_name(&self) -> &'static str {
        "Wayland"
    }

    pub(crate) fn open_picker(
        &self,
        parent: Option<AnyWindowHandle>,
    ) -> Result<crate::linux::open_pickers::Picker, crate::linux::open_pickers::PickerIsOpen> {
        let state = self.0.borrow();
        let window = match parent {
            Some(parent) => state
                .windows
                .values()
                .find(|window| window.handle() == parent),
            None => state.keyboard_focused_window.as_ref(),
        };
        let picker = window.map(|window| window.pickers.open()).transpose()?;
        let surface = window.map(|window| window.surface());
        let identifier = async move { WindowIdentifier::from_wayland(&surface?).await };
        Ok((Box::pin(identifier), picker))
    }
}

struct DmabufProbeState {
    device: Option<u64>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for DmabufProbeState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1, ()> for DmabufProbeState {
    fn event(
        _: &mut Self,
        _: &zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
        _: zwp_linux_dmabuf_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<zwp_linux_dmabuf_feedback_v1::ZwpLinuxDmabufFeedbackV1, ()> for DmabufProbeState {
    fn event(
        state: &mut Self,
        _: &zwp_linux_dmabuf_feedback_v1::ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_feedback_v1::Event::MainDevice { device } = event {
            if let Ok(bytes) = <[u8; 8]>::try_from(device.as_slice()) {
                state.device = Some(u64::from_ne_bytes(bytes));
            }
        }
    }
}

fn detect_compositor_gpu() -> Option<CompositorGpuHint> {
    let connection = Connection::connect_to_env().ok()?;
    let (globals, mut event_queue) = registry_queue_init::<DmabufProbeState>(&connection).ok()?;
    let queue_handle = event_queue.handle();

    let dmabuf: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 =
        globals.bind(&queue_handle, 4..=4, ()).ok()?;
    let feedback = dmabuf.get_default_feedback(&queue_handle, ());

    let mut state = DmabufProbeState { device: None };

    event_queue.roundtrip(&mut state).ok()?;

    feedback.destroy();
    dmabuf.destroy();

    crate::linux::compositor_gpu_hint_from_dev_t(state.device?)
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => match &interface[..] {
                "wl_seat" => {
                    let Ok(version) = wl_seat_version(version) else {
                        log::error!("ignoring wl_seat below the required version");
                        return;
                    };
                    let seat = registry.bind::<wl_seat::WlSeat, _, _>(name, version, qh, ());
                    state.seats.add(name, seat);
                    drop(state);
                    this.follow_current_seat(qh);
                }
                "wl_output" => {
                    let Ok(version) = wl_output_version(version) else {
                        log::error!("ignoring wl_output below the required version");
                        return;
                    };
                    let output = registry.bind::<wl_output::WlOutput, _, _>(name, version, qh, ());

                    state
                        .in_progress_outputs
                        .insert(output.id(), InProgressOutput::default());
                    state.output_globals.insert(name, output.id());
                    state.wl_outputs.insert(output.id(), output);
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((seat, change)) = state.seats.remove(name) {
                    drop(state);
                    this.apply_seat_change(change, qh);
                    seat.release();
                    return;
                }
                let Some(id) = state.output_globals.remove(&name) else {
                    return;
                };
                let was_complete = state.outputs.remove(&id).is_some();
                state.in_progress_outputs.remove(&id);
                if let Some(output) = state.wl_outputs.remove(&id)
                    && output.version() >= wl_output::REQ_RELEASE_SINCE
                {
                    output.release();
                }
                if was_complete {
                    drop(state);
                    this.report_displays_changed();
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(WaylandClientStatePtr: ignore xdg_activation_v1::XdgActivationV1);
delegate_noop!(WaylandClientStatePtr: ignore xdg_system_bell_v1::XdgSystemBellV1);
delegate_noop!(WaylandClientStatePtr: ignore wl_compositor::WlCompositor);
delegate_noop!(WaylandClientStatePtr: ignore wl_subcompositor::WlSubcompositor);
delegate_noop!(WaylandClientStatePtr: ignore wl_subsurface::WlSubsurface);
delegate_noop!(WaylandClientStatePtr: ignore wp_cursor_shape_device_v1::WpCursorShapeDeviceV1);
delegate_noop!(WaylandClientStatePtr: ignore wp_cursor_shape_manager_v1::WpCursorShapeManagerV1);
delegate_noop!(WaylandClientStatePtr: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(WaylandClientStatePtr: ignore zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1);
delegate_noop!(WaylandClientStatePtr: ignore wl_shm::WlShm);
delegate_noop!(WaylandClientStatePtr: ignore wl_shm_pool::WlShmPool);
delegate_noop!(WaylandClientStatePtr: ignore wl_buffer::WlBuffer);
delegate_noop!(WaylandClientStatePtr: ignore wl_region::WlRegion);
delegate_noop!(WaylandClientStatePtr: ignore wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1);
delegate_noop!(WaylandClientStatePtr: ignore zxdg_decoration_manager_v1::ZxdgDecorationManagerV1);
delegate_noop!(WaylandClientStatePtr: ignore zwlr_layer_shell_v1::ZwlrLayerShellV1);
delegate_noop!(WaylandClientStatePtr: ignore xdg_positioner::XdgPositioner);
delegate_noop!(WaylandClientStatePtr: ignore org_kde_kwin_blur_manager::OrgKdeKwinBlurManager);
delegate_noop!(WaylandClientStatePtr: ignore ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1);
delegate_noop!(WaylandClientStatePtr: ignore ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1);
delegate_noop!(WaylandClientStatePtr: ignore zwp_text_input_manager_v3::ZwpTextInputManagerV3);
delegate_noop!(WaylandClientStatePtr: ignore org_kde_kwin_blur::OrgKdeKwinBlur);
delegate_noop!(WaylandClientStatePtr: ignore wp_viewporter::WpViewporter);
delegate_noop!(WaylandClientStatePtr: ignore wp_viewport::WpViewport);
delegate_noop!(WaylandClientStatePtr: ignore wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1);

fn tab_target(
    state: &WaylandClientState,
    surface: usize,
    position: Point<Pixels>,
) -> Option<(WaylandWindowStatePtr, Point<Pixels>)> {
    if let Some((_, window)) = state
        .windows
        .iter()
        .find(|(id, _)| id.as_ptr() as usize == surface)
    {
        return Some((window.clone(), position));
    }
    if let Some((views, id)) = super::native_views::owner_of(surface) {
        let parent = state.windows.get(&views.parent_surface())?;
        return Some((parent.clone(), views.window_position(id, position)?));
    }
    crate::fast::composition::wayland::tab_target(state, surface, position)
}

struct DropSync;

struct OutsideDrop {
    sync: WlCallback,
    send: oneshot::Sender<Option<gpui::PointerTarget>>,
}

impl Dispatch<WlCallback, DropSync> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        callback: &WlCallback,
        _: wl_callback::Event,
        _: &DropSync,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();
        finish_outside_drop(&mut state.outside_drop, callback);
    }
}

fn finish_outside_drop(pending: &mut Option<OutsideDrop>, callback: &WlCallback) {
    if let Some(drop) = pending.take_if(|drop| &drop.sync == callback) {
        let _ = drop.send.send(None);
    }
}

impl Dispatch<WlCallback, ObjectId> for WaylandClientStatePtr {
    fn event(
        state: &mut WaylandClientStatePtr,
        callback: &wl_callback::WlCallback,
        event: wl_callback::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = state.get_client();
        let mut state = client.borrow_mut();
        let Some(window) = get_window(&mut state, surface_id) else {
            return;
        };
        drop(state);

        // The callback's timestamp uses a clock the protocol leaves unspecified,
        // so frame timing measures from receipt, as the other platforms do.
        if let wl_callback::Event::Done { .. } = event {
            window.frame_callback_fired(callback, PlatformFrameSignal::capture(Instant::now));
        }
    }
}

impl Dispatch<WlCallback, super::PlacementShown> for WaylandClientStatePtr {
    fn event(
        _: &mut WaylandClientStatePtr,
        _: &wl_callback::WlCallback,
        event: wl_callback::Event,
        shown: &super::PlacementShown,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            super::placement_shown(*shown);
        }
    }
}

pub(crate) fn get_window(
    state: &mut RefMut<WaylandClientState>,
    surface_id: &ObjectId,
) -> Option<WaylandWindowStatePtr> {
    state.windows.get(surface_id).cloned()
}

fn get_keyboard_window(
    state: &mut RefMut<WaylandClientState>,
    surface_id: &ObjectId,
) -> Option<WaylandWindowStatePtr> {
    crate::fast::composition::wayland::get_pointer_window(state, surface_id).or_else(|| {
        let (views, _) = super::native_view_of_surface(surface_id)?;
        get_window(state, &views.parent_surface())
    })
}

impl Dispatch<wl_surface::WlSurface, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        surface: &wl_surface::WlSurface,
        event: <wl_surface::WlSurface as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        let Some(window) = get_window(&mut state, &surface.id()) else {
            return;
        };
        #[allow(clippy::mutable_key_type)]
        let outputs = state.outputs.clone();
        drop(state);

        window.handle_surface_event(event, outputs);
    }
}

impl Dispatch<wl_output::WlOutput, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        output: &wl_output::WlOutput,
        event: <wl_output::WlOutput as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        let Some(in_progress_output) = state.in_progress_outputs.get_mut(&output.id()) else {
            return;
        };

        match event {
            wl_output::Event::Name { name } => {
                in_progress_output.name = Some(name);
            }
            wl_output::Event::Scale { factor } => {
                in_progress_output.scale = Some(factor);
            }
            wl_output::Event::Geometry {
                x,
                y,
                subpixel,
                transform,
                ..
            } => {
                in_progress_output.transform = transform.into_result().ok();
                in_progress_output.position = Some(point(DevicePixels(x), DevicePixels(y)));
                if let WEnum::Value(subpixel) = subpixel {
                    in_progress_output.subpixel = Some(subpixel);
                }
            }
            wl_output::Event::Mode {
                flags,
                width,
                height,
                refresh,
            } => {
                // Compositors before wl_output v4 may also list modes the
                // output isn't using.
                if let WEnum::Value(flags) = flags
                    && flags.contains(wl_output::Mode::Current)
                {
                    in_progress_output.size = Some(size(DevicePixels(width), DevicePixels(height)));
                    in_progress_output.refresh_interval = refresh_interval_from_millihertz(refresh);
                }
            }
            wl_output::Event::Done => {
                let Some(complete) = in_progress_output.complete() else {
                    return;
                };
                let id = output.id();
                state.outputs.insert(id.clone(), complete.clone());
                let windows = state.windows.values().cloned().collect::<Vec<_>>();
                drop(state);
                for window in windows {
                    window.handle_output_changed(&id, &complete);
                }
                this.report_displays_changed();
            }
            _ => {}
        }
    }
}

impl Dispatch<xdg_surface::XdgSurface, ObjectId> for WaylandClientStatePtr {
    fn event(
        state: &mut Self,
        _: &xdg_surface::XdgSurface,
        event: xdg_surface::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = state.get_client();
        let mut state = client.borrow_mut();
        let Some(window) = get_window(&mut state, surface_id) else {
            return;
        };
        drop(state);
        window.handle_xdg_surface_event(event);
    }
}

impl Dispatch<xdg_toplevel::XdgToplevel, ObjectId> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &xdg_toplevel::XdgToplevel,
        event: <xdg_toplevel::XdgToplevel as Proxy>::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();
        let Some(window) = get_window(&mut state, surface_id) else {
            return;
        };

        drop(state);
        let should_close = window.handle_toplevel_event(event);

        if should_close {
            // The close logic will be handled in drop_window()
            window.close();
        }
    }
}

impl Dispatch<zwlr_layer_surface_v1::ZwlrLayerSurfaceV1, ObjectId> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &zwlr_layer_surface_v1::ZwlrLayerSurfaceV1,
        event: <zwlr_layer_surface_v1::ZwlrLayerSurfaceV1 as Proxy>::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();
        let Some(window) = get_window(&mut state, surface_id) else {
            return;
        };

        drop(state);
        let should_close = window.handle_layersurface_event(event);

        if should_close {
            // Close logic will be handled in drop_window()
            window.close();
        }
    }
}

impl Dispatch<xdg_popup::XdgPopup, ObjectId> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &xdg_popup::XdgPopup,
        event: <xdg_popup::XdgPopup as Proxy>::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();
        let Some(window) = get_window(&mut state, surface_id) else {
            return;
        };

        drop(state);
        let should_close = window.handle_popup_event(event);

        if should_close {
            // The close logic will be handled in drop_window()
            window.close();
        }
    }
}

impl Dispatch<xdg_wm_base::XdgWmBase, ()> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        wm_base: &xdg_wm_base::XdgWmBase,
        event: <xdg_wm_base::XdgWmBase as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            wm_base.pong(serial);
        }
    }
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, PendingActivation>
    for WaylandClientStatePtr
{
    fn event(
        this: &mut Self,
        token: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: <xdg_activation_token_v1::XdgActivationTokenV1 as Proxy>::Event,
        pending_activation: &PendingActivation,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        if let xdg_activation_token_v1::Event::Done { token } = event {
            let executor = state.common.borrow().background_executor.clone();
            let environment = state.graphical_environment.clone();
            match pending_activation {
                PendingActivation::Uri(uri) => {
                    open_uri_internal(executor, uri, Some(token), environment)
                }
                PendingActivation::Path(path) => {
                    reveal_path_internal(executor, path.clone(), Some(token), environment)
                }
                PendingActivation::Window(window) => {
                    let activation = state.globals.activation.clone();
                    if let (Some(window), Some(activation)) =
                        (get_window(&mut state, window), activation)
                    {
                        activation.activate(token, &window.surface());
                    }
                }
            }
        }

        token.destroy();
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WaylandClientStatePtr {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        {
            let change = state
                .get_client()
                .borrow_mut()
                .seats
                .set_devices(seat, SeatDevices::of(capabilities));
            state.apply_seat_change(change, qh);
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();
        match event {
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                state.repeat.set_rate(
                    rate.max(0) as u32,
                    Duration::from_millis(delay.max(0) as u64),
                );
            }
            wl_keyboard::Event::Keymap { format, fd, size } => {
                let loaded = {
                    let state = &mut *state;
                    state.keymap.load(format, fd, size, &mut state.repeat)
                };
                state.compose.keymap_changed();
                let failed = loaded.log_err().is_none();
                let notify_modifiers = failed || state.keymap.mask.is_some();
                let window = state.keyboard_focused_window.clone();
                let clear_pre_edit = failed && state.pre_edit_text.take().is_some();
                drop(state);
                if clear_pre_edit && let Some(window) = window {
                    window.handle_ime(ImeInput::DeleteText);
                }
                if notify_modifiers {
                    this.handle_modifiers_changed();
                }
                this.handle_keyboard_layout_change();
            }
            wl_keyboard::Event::Enter { surface, .. } => {
                let entered = get_keyboard_window(&mut state, &surface.id());
                let previous = state.pending_keyboard_leave.take();
                let same_window = matches!(
                    (&previous, &entered),
                    (Some(previous), Some(entered)) if previous.ptr_eq(entered)
                );
                state.keyboard_focused_window = entered.clone();
                if let Some(window) = entered.as_ref()
                    && window.toplevel().is_some()
                    && !window.is_floating()
                {
                    state.last_active_window = Some(window.clone());
                }
                if previous.is_some() {
                    if let Some(compose) = state.compose.loaded() {
                        compose.reset();
                    }
                    state.pre_edit_text.take();
                }
                if !same_window && entered.is_some() {
                    state.enter_token = Some(());
                }
                drop(state);
                if let Some(previous) = previous {
                    previous.handle_ime(ImeInput::DeleteText);
                    if !same_window {
                        previous.set_focused(false);
                    }
                }
                if !same_window && let Some(window) = entered {
                    window.set_focused(true);
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                state.keyboard_left();
                state.modifiers = Modifiers::none();
                state.capslock = Capslock::default();
            }
            wl_keyboard::Event::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
                ..
            } => {
                let mask = ModifierMask {
                    depressed: mods_depressed,
                    latched: mods_latched,
                    locked: mods_locked,
                    group,
                };
                let layout_changed = {
                    let state = &mut *state;
                    state.keymap.set_modifiers(mask, &mut state.repeat)
                };
                drop(state);
                this.handle_modifiers_changed();
                if layout_changed {
                    this.handle_keyboard_layout_change();
                }
            }
            wl_keyboard::Event::Key {
                serial,
                time,
                key,
                state: WEnum::Value(key_state),
            } => {
                let pressed = key_state == wl_keyboard::KeyState::Pressed;
                let repeat_delay = state.repeat.delay;
                let repeats = state.fast_resent_keys.repeats(
                    key,
                    time,
                    pressed,
                    Instant::now(),
                    repeat_delay,
                );
                if pressed {
                    let focused_surface = state
                        .keyboard_focused_window
                        .as_ref()
                        .map(|window| window.surface());
                    state.serial_tracker.update_with_focused_surface(
                        SerialKind::KeyPress,
                        serial,
                        focused_surface,
                    );
                }

                let focused_window = state.keyboard_focused_window.clone();
                let Some(focused_window) = focused_window else {
                    return;
                };
                let keycode = Keycode::from(key + MIN_KEYCODE);
                let plan = {
                    let state = &mut *state;
                    let Some(keymap_state) = &state.keymap.state else {
                        return;
                    };
                    plan_key_event(&mut state.repeat, keymap_state, key_state, keycode)
                };
                let repeat_id = plan.repeat_id;
                let keysym = plan.keysym;
                if keysym == xkb::Keysym::Escape
                    && key_state == wl_keyboard::KeyState::Pressed
                    && (state.outside_drop.take().is_some()
                        || state
                            .host
                            .as_ref()
                            .is_some_and(|h| h.host.cancel_tab_drag()))
                {
                    if let Some(host) = &state.host {
                        host.host.claim_native_key(time, key);
                    }
                    return;
                }
                let Some(keymap_state) = &state.keymap.state else {
                    return;
                };

                if focused_window.native_keyboard() {
                    if !pressed && !plan.modifier {
                        gpui::note_key_let_go();
                    }
                    let keystroke = (pressed && !plan.modifier)
                        .then(|| keystroke_from_xkb(keymap_state, state.modifiers, keycode));
                    drop(state);
                    if let Some(keystroke) = keystroke {
                        let event = KeyDownEvent {
                            keystroke: keystroke.clone(),
                            is_held: false,
                            prefer_character_input: false,
                        };
                        let repeat = if repeats {
                            gpui::NativeRepeat::SeemsTo
                        } else {
                            gpui::NativeRepeat::No
                        };
                        let used = gpui::dispatch_native_key(repeat, Vec::new(), || {
                            focused_window.offer_key_before_native_view(event)
                        });
                        if claims_key(
                            true,
                            true,
                            true,
                            false,
                            used,
                            this.keyboard_moved_in_batch(),
                        ) {
                            focused_window.claim_native_key(time, key);
                        }
                        if repeat_continues(
                            RepeatTarget::Page,
                            true,
                            focused_window.native_keyboard(),
                            used,
                        ) {
                            this.start_key_repeat(
                                repeat_id,
                                keycode,
                                RepeatTarget::Page,
                                keystroke,
                            );
                        }
                    }
                    return;
                }

                match key_state {
                    wl_keyboard::KeyState::Pressed if !plan.modifier => {
                        let mut keystroke =
                            keystroke_from_xkb(keymap_state, state.modifiers, keycode);
                        if let Some(mut compose) = state.compose.take() {
                            compose.feed(keysym);
                            match compose.status() {
                                xkb::Status::Composing => {
                                    keystroke.key_char = None;
                                    state.pre_edit_text =
                                        compose.utf8().or(keystroke_underlying_dead_key(keysym));
                                    let pre_edit =
                                        state.pre_edit_text.clone().unwrap_or(String::default());
                                    drop(state);
                                    focused_window.handle_ime(ImeInput::SetMarkedText(pre_edit));
                                    state = client.borrow_mut();
                                }

                                xkb::Status::Composed => {
                                    state.pre_edit_text.take();
                                    keystroke.key_char = compose.utf8();
                                    if let Some(keysym) = compose.keysym() {
                                        keystroke.key = xkb::keysym_get_name(keysym);
                                    }
                                }
                                xkb::Status::Cancelled => {
                                    let pre_edit = state.pre_edit_text.take();
                                    let new_pre_edit = keystroke_underlying_dead_key(keysym);
                                    state.pre_edit_text = new_pre_edit.clone();
                                    drop(state);
                                    if let Some(pre_edit) = pre_edit {
                                        focused_window.handle_ime(ImeInput::InsertText(pre_edit));
                                    }
                                    if let Some(current_key) = new_pre_edit {
                                        focused_window
                                            .handle_ime(ImeInput::SetMarkedText(current_key));
                                    }
                                    compose.feed(keysym);
                                    state = client.borrow_mut();
                                }
                                _ => {}
                            }
                            state.compose.put_back(compose);
                        }
                        let input = PlatformInput::KeyDown(KeyDownEvent {
                            keystroke: keystroke.clone(),
                            is_held: false,
                            prefer_character_input: false,
                        });
                        let modifiers = state.modifiers;

                        drop(state);
                        if claims_key(
                            false,
                            focused_window.has_native_views(),
                            true,
                            false,
                            false,
                            this.keyboard_moved_in_batch(),
                        ) {
                            focused_window.claim_native_key(time, key);
                        }
                        let key = gpui::NativeKey {
                            code: keycode.raw(),
                            modifiers,
                            layout: 0,
                            repeat: false,
                        };
                        gpui::with_native_key(key, || {
                            gpui::dispatch_native_key(repeats, Vec::new(), || {
                                focused_window.handle_input(input)
                            })
                        });
                        client.borrow_mut().fast_resent_keys.handled(Instant::now());
                        this.start_key_repeat(repeat_id, keycode, RepeatTarget::Window, keystroke);
                    }
                    wl_keyboard::KeyState::Released if !plan.modifier => {
                        let input = PlatformInput::KeyUp(KeyUpEvent {
                            keystroke: keystroke_from_xkb(keymap_state, state.modifiers, keycode),
                        });

                        drop(state);
                        focused_window.handle_input(input);
                        client.borrow_mut().fast_resent_keys.handled(Instant::now());
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        text_input: &zwp_text_input_v3::ZwpTextInputV3,
        event: <zwp_text_input_v3::ZwpTextInputV3 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();
        match event {
            zwp_text_input_v3::Event::Enter { surface } => {
                let surface_id = surface.id();
                let entered_window = get_keyboard_window(&mut state, &surface_id);
                state.text_input_entered = entered_window.is_some();
                state.text_input_entered_surface = entered_window.is_some().then_some(surface_id);
                drop(state);
                if let Some(window) = entered_window {
                    window.update_ime_enabled();
                }
            }
            zwp_text_input_v3::Event::Leave { surface } => {
                let leaving_surface = surface.is_alive().then(|| surface.id());
                if !text_input_leave_matches(
                    state.text_input_entered_surface.as_ref(),
                    leaving_surface.as_ref(),
                ) {
                    return;
                }
                state.text_input_entered = false;
                state.text_input_entered_surface = None;
                drop(state);
                this.disable_ime();
            }
            zwp_text_input_v3::Event::CommitString { text } => {
                state.composing = false;
                let Some(window) = state.keyboard_focused_window.clone() else {
                    return;
                };
                if window.native_keyboard() {
                    return;
                }

                if let Some(commit_text) = text {
                    drop(state);
                    // IBus Intercepts keys like `a`, `b`, but those keys are needed for vim mode.
                    // We should only send ASCII characters to Zed, otherwise a user could remap a letter like `か` or `相`.
                    if commit_text.len() == 1 {
                        window.handle_input(PlatformInput::KeyDown(KeyDownEvent {
                            keystroke: Keystroke {
                                modifiers: Modifiers::default(),
                                key: commit_text.clone(),
                                key_char: Some(commit_text),
                                shift_consumed: false,
                            },
                            is_held: false,
                            prefer_character_input: false,
                        }));
                    } else {
                        window.handle_ime(ImeInput::InsertText(commit_text));
                    }
                }
            }
            zwp_text_input_v3::Event::PreeditString { text, .. } => {
                state.composing = true;
                state.ime_pre_edit = text;
            }
            zwp_text_input_v3::Event::Done { serial } => {
                let last_serial = state.serial_tracker.get(SerialKind::InputMethod);
                state.serial_tracker.update(SerialKind::InputMethod, serial);
                let Some(window) = state.keyboard_focused_window.clone() else {
                    return;
                };
                if window.native_keyboard() {
                    state.ime_pre_edit = None;
                    state.composing = false;
                    return;
                }

                if let Some(text) = state.ime_pre_edit.take() {
                    drop(state);
                    window.handle_ime(ImeInput::SetMarkedText(text));
                    if let Some(area) = window.get_ime_area() {
                        let mut state = client.borrow_mut();
                        set_ime_cursor_rectangle_after_done(
                            text_input,
                            &mut state.last_ime_cursor_rectangle,
                            area,
                            last_serial.as_raw() == serial,
                        );
                    }
                } else {
                    state.composing = false;
                    drop(state);
                    window.handle_ime(ImeInput::DeleteText);
                }
            }
            _ => {}
        }
    }
}

fn linux_button_to_gpui(button: u32) -> Option<MouseButton> {
    // These values are coming from <linux/input-event-codes.h>.
    const BTN_LEFT: u32 = 0x110;
    const BTN_RIGHT: u32 = 0x111;
    const BTN_MIDDLE: u32 = 0x112;
    const BTN_SIDE: u32 = 0x113;
    const BTN_EXTRA: u32 = 0x114;
    const BTN_FORWARD: u32 = 0x115;
    const BTN_BACK: u32 = 0x116;

    Some(match button {
        BTN_LEFT => MouseButton::Left,
        BTN_RIGHT => MouseButton::Right,
        BTN_MIDDLE => MouseButton::Middle,
        BTN_BACK | BTN_SIDE => MouseButton::Navigate(NavigationDirection::Back),
        BTN_FORWARD | BTN_EXTRA => MouseButton::Navigate(NavigationDirection::Forward),
        _ => return None,
    })
}

impl Dispatch<wl_pointer::WlPointer, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        wl_pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let entered = match &event {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => this.pointer_entered(
                &surface.id(),
                point(px(*surface_x as f32), px(*surface_y as f32)),
            ),
            _ => Enter::Fresh,
        };
        let mut state = client.borrow_mut();

        match event {
            wl_pointer::Event::Enter { serial, .. } if entered == Enter::WaitOverPage => {
                state.serial_tracker.update(SerialKind::MouseEnter, serial);
            }
            wl_pointer::Event::Enter {
                serial,
                surface,
                surface_x,
                surface_y,
                ..
            } => {
                let position = point(px(surface_x as f32), px(surface_y as f32));
                let position = crate::fast::composition::wayland::pointer_position(
                    &mut state,
                    Some(&surface.id()),
                    position,
                );
                state.serial_tracker.update(SerialKind::MouseEnter, serial);
                state.mouse_location = Some(position);
                if entered != Enter::KeepDragging {
                    state.button_pressed = None;
                }
                let pressed_button = state.button_pressed;

                state.page_pointer = super::PagePointer::entered(
                    &surface.id(),
                    point(px(surface_x as f32), px(surface_y as f32)),
                );
                let window = crate::fast::composition::wayland::get_pointer_window(
                    &mut state,
                    &surface.id(),
                );
                if let Some(window) = window {
                    state.mouse_focused_window = Some(window.clone());

                    state.enter_token = None;
                    state.restore_cursor_after_hide();
                    if let Some(style) = state.cursor_style {
                        if let Some(cursor_shape_device) = &state.cursor_shape_device {
                            cursor_shape_device.set_shape(serial, to_shape(style));
                        } else {
                            let scale = window.primary_output_scale();
                            state.cursor.set_icon(
                                wl_pointer,
                                serial,
                                cursor_style_to_icon_names(style),
                                scale,
                            );
                        }
                    }
                    let modifiers = state.modifiers;
                    drop(state);
                    window.set_hovered(true);
                    // No Motion follows Enter unless the pointer keeps moving, so synthesize
                    // a MouseMove to establish hover at the entry position.
                    window.handle_input(PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        pressed_button,
                        modifiers,
                    }));
                } else if let Some(page) = state.page_pointer.clone() {
                    let window = get_window(&mut state, &page.views.parent_surface());
                    drop(state);
                    if let Some(window) = window {
                        window.handle_input(PlatformInput::NativeViewPointer(
                            NativeViewPointerEvent {
                                page: Some(gpui::HoveredPage::View(page.id)),
                            },
                        ));
                    }
                }
            }
            wl_pointer::Event::Leave { .. } => {
                drop(state);
                this.pointer_left_surface();
            }
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } if state.held_pointer.over_page() => {
                state.dragged_over_page(point(px(surface_x as f32), px(surface_y as f32)));
            }
            wl_pointer::Event::Button {
                button,
                state: WEnum::Value(button_state),
                ..
            } if state.held_pointer.ignores_button(
                button_state == wl_pointer::ButtonState::Released
                    && linux_button_to_gpui(button) == state.button_pressed,
            ) => {}
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => {
                if state.mouse_focused_window.is_none() {
                    if let Some(page) = &mut state.page_pointer {
                        page.moved(point(px(surface_x as f32), px(surface_y as f32)));
                    }
                    return;
                }
                state.mouse_location = Some(crate::fast::composition::wayland::pointer_position(
                    &mut state,
                    None,
                    point(px(surface_x as f32), px(surface_y as f32)),
                ));
                state.restore_cursor_after_hide();

                if let Some(window) = state.mouse_focused_window.clone() {
                    if window.is_blocked() {
                        let default_style = CursorStyle::Arrow;
                        if state.cursor_style != Some(default_style) {
                            let serial = state.serial_tracker.get(SerialKind::MouseEnter);
                            state.cursor_style = Some(default_style);

                            if let Some(cursor_shape_device) = &state.cursor_shape_device {
                                cursor_shape_device
                                    .set_shape(serial.as_raw(), to_shape(default_style));
                            } else {
                                // cursor-shape-v1 isn't supported, set the cursor using a surface.
                                let wl_pointer = state
                                    .wl_pointer
                                    .clone()
                                    .expect("window is focused by pointer");
                                let scale = window.primary_output_scale();
                                state.cursor.set_icon(
                                    &wl_pointer,
                                    serial.as_raw(),
                                    cursor_style_to_icon_names(default_style),
                                    scale,
                                );
                            }
                        }
                    }
                    if state
                        .keyboard_focused_window
                        .as_ref()
                        .is_some_and(|keyboard_window| window.ptr_eq(keyboard_window))
                    {
                        state.enter_token = None;
                    }
                    let position = state.mouse_location.unwrap();
                    let left_held = state.fast_move_press.is_some();
                    let start_move = state
                        .fast_move_gate
                        .moved((f32::from(position.x), f32::from(position.y)), left_held)
                        .then_some(state.fast_move_press)
                        .flatten();
                    let input = PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        pressed_button: state.button_pressed,
                        modifiers: state.modifiers,
                    });
                    drop(state);
                    if let Some(press) = start_move {
                        window.begin_window_move(Some(press));
                    }
                    window.handle_input(input);
                }
            }
            wl_pointer::Event::Button {
                serial,
                button,
                state: WEnum::Value(button_state),
                ..
            } => {
                // Record presses only. Requests referencing this serial (popup grabs,
                // interactive moves) are declined when given a release serial.
                if button_state == wl_pointer::ButtonState::Pressed {
                    let focused_surface = state
                        .mouse_focused_window
                        .as_ref()
                        .map(|window| window.surface());
                    state.serial_tracker.update_with_focused_surface(
                        SerialKind::MousePress,
                        serial,
                        focused_surface,
                    );
                }
                let over_gpui = state.mouse_focused_window.is_some();
                note_raw_press(&mut state.click, over_gpui, button_state);
                let button = linux_button_to_gpui(button);
                let Some(button) = button else { return };
                if button == MouseButton::Left && button_state == wl_pointer::ButtonState::Released
                {
                    state.fast_move_gate.released();
                    state.fast_move_press = None;
                }
                if state.mouse_focused_window.is_none() {
                    if let Some(page) = &mut state.page_pointer
                        && page
                            .starts_grab(button, button_state == wl_pointer::ButtonState::Pressed)
                    {
                        let page = page.clone();
                        let target = page.target();
                        let caught = page.window_position().and_then(|position| {
                            let window = get_window(&mut state, &page.views.parent_surface())?;
                            (target.is_none() || window.catches_page_click(position))
                                .then_some((window, position))
                        });
                        let modifiers = state.modifiers;
                        drop(state);
                        if let Some((id, _, _)) = target {
                            page.views.notify_focused(id);
                        }
                        if let Some((window, position)) = caught {
                            window.handle_input(PlatformInput::MouseDown(MouseDownEvent {
                                button,
                                position,
                                modifiers,
                                click_count: 1,
                                first_mouse: false,
                            }));
                            window.handle_input(PlatformInput::MouseUp(MouseUpEvent {
                                button,
                                position,
                                modifiers,
                                click_count: 1,
                            }));
                        }
                    }
                    return;
                }
                match button_state {
                    wl_pointer::ButtonState::Pressed => {
                        if let Some(window) = state.mouse_focused_window.clone() {
                            drop(state);
                            this.settle_before_press(&window);
                            state = client.borrow_mut();
                        }
                        let location = state.mouse_location.unwrap();
                        state.click.press(button, location, Instant::now());

                        state.button_pressed = Some(button);
                        if let Some(window) = &state.mouse_focused_window {
                            window.keep_pointer(true);
                        }
                        if button == MouseButton::Left {
                            state.fast_move_gate.pressed(
                                (f32::from(location.x), f32::from(location.y)),
                                crate::fast::window_move_gate::MOVE_SLOP,
                            );
                            state.fast_move_press = Some(serial);
                        }

                        if let Some(window) = state.mouse_focused_window.clone() {
                            let input = PlatformInput::MouseDown(MouseDownEvent {
                                button,
                                position: state.mouse_location.unwrap(),
                                modifiers: state.modifiers,
                                click_count: state.click.current(),
                                first_mouse: state.enter_token.take().is_some(),
                            });
                            drop(state);
                            window.handle_input(input);
                        }
                    }
                    wl_pointer::ButtonState::Released => {
                        if button == MouseButton::Left
                            && state.button_pressed == Some(button)
                            && let Some(host) = &state.host
                        {
                            host.host.cancel_tab_drag();
                        }
                        state.button_pressed = None;
                        let over_page = state.held_pointer.released();

                        if let Some(window) = state.mouse_focused_window.clone() {
                            let input = PlatformInput::MouseUp(MouseUpEvent {
                                button,
                                position: state.mouse_location.unwrap(),
                                modifiers: state.modifiers,
                                click_count: state.click.current(),
                            });
                            drop(state);
                            window.keep_pointer(false);
                            window.handle_input(input);
                        }
                        if over_page {
                            this.released_over_page();
                        }
                    }
                    _ => {}
                }
            }

            // Axis Events
            wl_pointer::Event::AxisSource {
                axis_source: WEnum::Value(axis_source),
            } if state.axis_source != axis_source => {
                state.fast_wheel.stop();
                state.axis_source = axis_source;
            }
            wl_pointer::Event::AxisStop {
                axis: WEnum::Value(axis),
                ..
            } => {
                let axis = state.scroll_axis(axis);
                state.fast_wheel.axis(axis).stop();
            }
            wl_pointer::Event::Axis {
                axis: WEnum::Value(axis),
                value,
                ..
            } => {
                let axis = state.scroll_axis(axis);
                let axis_modifier = match axis {
                    wl_pointer::Axis::VerticalScroll => state.vertical_modifier,
                    wl_pointer::Axis::HorizontalScroll => state.horizontal_modifier,
                    _ => 1.0,
                };
                state.scroll_event_received = true;
                if state.axis_source == AxisSource::Wheel {
                    state
                        .fast_wheel
                        .axis(axis)
                        .add_motion(value as f32 * axis_modifier);
                    return;
                }
                let scroll_delta = state
                    .continuous_scroll_delta
                    .get_or_insert(point(px(0.0), px(0.0)));
                let modifier = 3.0;
                match axis {
                    wl_pointer::Axis::VerticalScroll => {
                        scroll_delta.y += px(value as f32 * modifier * axis_modifier);
                    }
                    wl_pointer::Axis::HorizontalScroll => {
                        scroll_delta.x += px(value as f32 * modifier * axis_modifier);
                    }
                    _ => unreachable!(),
                }
            }
            wl_pointer::Event::AxisDiscrete {
                axis: WEnum::Value(axis),
                discrete,
            } => {
                state.scroll_event_received = true;
                let axis = state.scroll_axis(axis);
                let axis_modifier = match axis {
                    wl_pointer::Axis::VerticalScroll => state.vertical_modifier,
                    wl_pointer::Axis::HorizontalScroll => state.horizontal_modifier,
                    _ => 1.0,
                };

                let scroll_delta = state.discrete_scroll_delta.get_or_insert(point(0.0, 0.0));
                match axis {
                    wl_pointer::Axis::VerticalScroll => {
                        scroll_delta.y += discrete as f32 * axis_modifier * SCROLL_LINES;
                    }
                    wl_pointer::Axis::HorizontalScroll => {
                        scroll_delta.x += discrete as f32 * axis_modifier * SCROLL_LINES;
                    }
                    _ => unreachable!(),
                }
            }
            wl_pointer::Event::AxisValue120 {
                axis: WEnum::Value(axis),
                value120,
            } => {
                state.scroll_event_received = true;
                let axis = state.scroll_axis(axis);
                state.fast_wheel.axis(axis).mark_value120();
                let axis_modifier = match axis {
                    wl_pointer::Axis::VerticalScroll => state.vertical_modifier,
                    wl_pointer::Axis::HorizontalScroll => state.horizontal_modifier,
                    _ => unreachable!(),
                };

                let scroll_delta = state.discrete_scroll_delta.get_or_insert(point(0.0, 0.0));
                let wheel_percent = value120 as f32 / 120.0;
                match axis {
                    wl_pointer::Axis::VerticalScroll => {
                        scroll_delta.y += wheel_percent * axis_modifier * SCROLL_LINES;
                    }
                    wl_pointer::Axis::HorizontalScroll => {
                        scroll_delta.x += wheel_percent * axis_modifier * SCROLL_LINES;
                    }
                    _ => unreachable!(),
                }
            }
            wl_pointer::Event::Frame => {
                if state.scroll_event_received {
                    state.scroll_event_received = false;
                    let continuous = state.continuous_scroll_delta.take();
                    let discrete = state.discrete_scroll_delta.take();
                    let discrete = state.fast_wheel.frame(discrete);
                    if let Some(continuous) = continuous {
                        if let Some(window) = state.mouse_focused_window.clone() {
                            let input = PlatformInput::Scroll(ScrollEvent {
                                position: state.mouse_location.unwrap(),
                                delta: ScrollDelta::Pixels(continuous),
                                modifiers: state.modifiers,
                                touch_phase: TouchPhase::Moved,
                                source: ScrollSource::Pointer,
                                ..Default::default()
                            });
                            drop(state);
                            window.handle_input(input);
                        }
                    } else if let Some(discrete) = discrete
                        && let Some(window) = state.mouse_focused_window.clone()
                    {
                        let input = PlatformInput::Scroll(ScrollEvent {
                            position: state.mouse_location.unwrap(),
                            delta: ScrollDelta::Lines(discrete),
                            modifiers: state.modifiers,
                            touch_phase: TouchPhase::Moved,
                            source: ScrollSource::Pointer,
                            ..Default::default()
                        });
                        drop(state);
                        window.handle_input(input);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();
        let local = |x: f64, y: f64| point(px(x as f32), px(y as f32));

        match event {
            wl_touch::Event::Down {
                serial,
                surface,
                id,
                x,
                y,
                ..
            } => {
                let surface = surface.id();
                let mut target = None;
                if !state.mouse_held() {
                    target = crate::fast::composition::wayland::touch_target(
                        &mut state,
                        &surface,
                        local(x, y),
                    );
                    state.serial_tracker.update_with_focused_surface(
                        SerialKind::MousePress,
                        serial,
                        target.as_ref().map(|(window, _)| window.surface()),
                    );
                }
                let target = target.map(|(window, position)| (surface, window, position));
                let landed = state.touches.down(id, target);
                drop(state);
                if let Some(touch) = landed.lost {
                    touch
                        .window
                        .handle_input(touch.input(TouchPhase::Cancelled));
                }
                if let Some(touch) = landed.begun {
                    this.settle_before_press(&touch.window);
                    touch.window.handle_input(touch.input(TouchPhase::Started));
                }
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                let Some(surface) = state.touches.surface(id) else {
                    return;
                };
                let Some((_, position)) = crate::fast::composition::wayland::touch_target(
                    &mut state,
                    &surface,
                    local(x, y),
                ) else {
                    return;
                };
                let Some(touch) = state.touches.moved(id, position) else {
                    return;
                };
                drop(state);
                touch.window.handle_input(touch.input(TouchPhase::Moved));
            }
            wl_touch::Event::Up { id, .. } => {
                let Some(touch) = state.touches.up(id) else {
                    return;
                };
                let surface_shown = crate::fast::composition::wayland::get_pointer_window(
                    &mut state,
                    &touch.surface,
                )
                .is_some();
                let phase = if surface_shown && !state.mouse_held() {
                    TouchPhase::Ended
                } else {
                    TouchPhase::Cancelled
                };
                state.lifting_touch = true;
                drop(state);
                touch.window.handle_input(touch.input(phase));
                client.borrow_mut().lifting_touch = false;
            }
            wl_touch::Event::Cancel => {
                drop(state);
                this.cancel_touches();
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_pointer_gestures_v1::ZwpPointerGesturesV1, ()> for WaylandClientStatePtr {
    fn event(
        _this: &mut Self,
        _: &zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
        _: <zwp_pointer_gestures_v1::ZwpPointerGesturesV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // The gesture manager doesn't generate events
    }
}

impl Dispatch<zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1, ()>
    for WaylandClientStatePtr
{
    fn event(
        this: &mut Self,
        _: &zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1,
        event: <zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use gpui::PinchEvent;

        let client = this.get_client();
        let mut state = client.borrow_mut();

        let Some(window) = state.mouse_focused_window.clone() else {
            return;
        };

        match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin {
                serial: _,
                time,
                surface: _,
                fingers: _,
            } => {
                state.pinch_scale = 1.0;
                let input = PlatformInput::Pinch(PinchEvent {
                    position: state.mouse_location.unwrap_or(point(px(0.0), px(0.0))),
                    delta: 0.0,
                    modifiers: state.modifiers,
                    phase: TouchPhase::Started,
                    timestamp: Some(Duration::from_millis(time.into())),
                });
                drop(state);
                window.handle_input(input);
            }
            zwp_pointer_gesture_pinch_v1::Event::Update { time, scale, .. } => {
                let new_absolute_scale = scale as f32;
                let previous_scale = state.pinch_scale;
                let zoom_delta = new_absolute_scale - previous_scale;
                state.pinch_scale = new_absolute_scale;

                let input = PlatformInput::Pinch(PinchEvent {
                    position: state.mouse_location.unwrap_or(point(px(0.0), px(0.0))),
                    delta: zoom_delta,
                    modifiers: state.modifiers,
                    phase: TouchPhase::Moved,
                    timestamp: Some(Duration::from_millis(time.into())),
                });
                drop(state);
                window.handle_input(input);
            }
            zwp_pointer_gesture_pinch_v1::Event::End {
                serial: _,
                time,
                cancelled: _,
            } => {
                state.pinch_scale = 1.0;
                let input = PlatformInput::Pinch(PinchEvent {
                    position: state.mouse_location.unwrap_or(point(px(0.0), px(0.0))),
                    delta: 0.0,
                    modifiers: state.modifiers,
                    phase: TouchPhase::Ended,
                    timestamp: Some(Duration::from_millis(time.into())),
                });
                drop(state);
                window.handle_input(input);
            }
            _ => {}
        }
    }
}

impl Dispatch<wp_fractional_scale_v1::WpFractionalScaleV1, ObjectId> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        event: <wp_fractional_scale_v1::WpFractionalScaleV1 as Proxy>::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        let Some(window) = get_window(&mut state, surface_id) else {
            return;
        };

        drop(state);
        window.handle_fractional_scale_event(event);
    }
}

impl Dispatch<zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1, ObjectId>
    for WaylandClientStatePtr
{
    fn event(
        this: &mut Self,
        _: &zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1,
        event: zxdg_toplevel_decoration_v1::Event,
        surface_id: &ObjectId,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();
        let Some(window) = get_window(&mut state, surface_id) else {
            return;
        };

        drop(state);
        window.handle_toplevel_decoration_event(event);
    }
}

const DROP_TYPE_TIME: Duration = Duration::from_millis(500);

fn receive_drop(
    data_offer: &wl_data_offer::WlDataOffer,
    kind: &str,
    connection: &Connection,
) -> anyhow::Result<filedescriptor::FileDescriptor> {
    let pipe = Pipe::new()?;
    data_offer.receive(kind.to_owned(), unsafe {
        BorrowedFd::borrow_raw(pipe.write.as_raw_fd())
    });
    connection.flush()?;
    Ok(pipe.read)
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        connection: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        match event {
            // Clipboard
            wl_data_device::Event::DataOffer { id: data_offer } => {
                state.data_offers.push(DataOffer::new(data_offer));
                if state.data_offers.len() > 2 {
                    // At most we store a clipboard offer and a drag and drop offer.
                    state.data_offers.remove(0).inner.destroy();
                }
            }
            wl_data_device::Event::Selection { id: data_offer } => {
                if let Some(offer) = data_offer {
                    let offer = state
                        .data_offers
                        .iter()
                        .find(|wrapper| wrapper.inner.id() == offer.id());
                    let offer = offer.cloned();
                    state.clipboard.set_offer(offer);
                } else {
                    state.clipboard.set_offer(None);
                }
            }

            // Drag and drop
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id: data_offer,
            } => {
                state.serial_tracker.update(SerialKind::DataDevice, serial);
                if let Some(data_offer) = data_offer {
                    let Some(drag_window) = crate::fast::composition::wayland::get_input_window(
                        &mut state,
                        &surface.id(),
                    ) else {
                        return;
                    };
                    let position = Point::new(x.into(), y.into());
                    let (uri_read_generation, left) =
                        state.drag.handle_enter(position, data_offer.clone());

                    const ACTIONS: DndAction = DndAction::Copy;
                    data_offer.set_actions(ACTIONS, ACTIONS);

                    let mut reader = state
                        .data_offers
                        .iter()
                        .find(|offer| offer.inner.id() == data_offer.id())
                        .map(DataOffer::drop_reader)
                        .unwrap_or_default();
                    state.drag.wants(serial, reader.wanted());

                    let this = this.clone();
                    let connection = connection.clone();
                    let common = state.common.borrow();
                    let background = common.background_executor.clone();
                    common
                        .foreground_executor
                        .clone()
                        .spawn(async move {
                            let still_here = || {
                                this.0.upgrade().is_some_and(|client| {
                                    client
                                        .borrow()
                                        .drag
                                        .is_uri_read_current(uri_read_generation)
                                })
                            };
                            let end = Instant::now() + PIPE_READ_TIMEOUT;
                            while still_here()
                                && let Some(kind) = reader.start_next()
                            {
                                let until = end - reader.time_kept_for_the_rest(DROP_TYPE_TIME);
                                let bytes = match receive_drop(&data_offer, kind, &connection) {
                                    Ok(fd) => {
                                        let read = async move {
                                            read_fd_up_to(fd, gpui::ExternalItems::MAX_BYTES, until)
                                        };
                                        background.spawn(read).await
                                    }
                                    Err(problem) => Err(problem),
                                };
                                reader.received(bytes.log_err().as_deref());
                            }
                            let Some(client) = this.0.upgrade() else {
                                data_offer.destroy();
                                return;
                            };
                            if !still_here() {
                                return;
                            }
                            let payload = reader.payload();
                            if payload.is_none() {
                                data_offer.accept(serial, None);
                            }
                            let inputs = client.borrow_mut().drag.complete_uri_read(
                                uri_read_generation,
                                drag_window,
                                payload,
                            );
                            for (drag_window, input) in inputs {
                                ask_drag_window(&client, &drag_window, input);
                            }
                        })
                        .detach();
                    drop(common);
                    drop(state);
                    if let Some((left_window, input)) = left {
                        left_window.handle_input(input);
                    }
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => {
                let Some((drag_window, input)) =
                    state.drag.handle_motion(Point::new(x.into(), y.into()))
                else {
                    return;
                };
                drop(state);
                ask_drag_window(&client, &drag_window, input);
            }
            wl_data_device::Event::Leave => {
                let input = state.drag.handle_leave();
                drop(state);
                if let Some((drag_window, input)) = input {
                    drag_window.handle_input(input);
                }
            }
            wl_data_device::Event::Drop => {
                let input = state.drag.handle_drop();
                drop(state);
                if let Some((drag_window, input)) = input {
                    ask_drag_window(&client, &drag_window, input);
                }
            }
            _ => {}
        }
    }

    event_created_child!(WaylandClientStatePtr, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, ()> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        data_offer: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        if let wl_data_offer::Event::Offer { mime_type } = event {
            if let Some(offer) = state
                .data_offers
                .iter_mut()
                .find(|wrapper| wrapper.inner.id() == data_offer.id())
            {
                offer.add_mime_type(mime_type);
            }
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, DataSourceKind> for WaylandClientStatePtr {
    fn event(
        this: &mut Self,
        data_source: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        kind: &DataSourceKind,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        match (kind, event) {
            (DataSourceKind::Clipboard(item), wl_data_source::Event::Send { mime_type, fd }) => {
                state.clipboard.send(item, mime_type, fd);
            }
            (DataSourceKind::Clipboard(_), wl_data_source::Event::Cancelled) => {
                data_source.destroy();
            }
            (DataSourceKind::Drag, wl_data_source::Event::Send { fd, .. }) => {
                let Some(external_drag) = state.external_drag.as_ref() else {
                    return;
                };
                let bytes = external_drag.bytes.clone();
                state.clipboard.send_bytes(fd, bytes);
            }
            (
                DataSourceKind::Drag,
                wl_data_source::Event::DndFinished | wl_data_source::Event::Cancelled,
            ) => {
                let Some(external_drag) = state.external_drag.take() else {
                    return;
                };
                external_drag.source.destroy();

                let input = PlatformInput::FileDrop(FileDropEvent::Ended);
                drop(state);
                external_drag.window.handle_input(input);
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, ()>
    for WaylandClientStatePtr
{
    fn event(
        this: &mut Self,
        _: &zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1,
        event: zwp_primary_selection_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        match event {
            zwp_primary_selection_device_v1::Event::DataOffer { offer } => {
                let old_offer = state.primary_data_offer.replace(DataOffer::new(offer));
                if let Some(old_offer) = old_offer {
                    old_offer.inner.destroy();
                }
            }
            zwp_primary_selection_device_v1::Event::Selection { id: data_offer } => {
                if data_offer.is_some() {
                    let offer = state.primary_data_offer.clone();
                    state.clipboard.set_primary_offer(offer);
                } else {
                    state.clipboard.set_primary_offer(None);
                }
            }
            _ => {}
        }
    }

    event_created_child!(WaylandClientStatePtr, zwp_primary_selection_device_v1::ZwpPrimarySelectionDeviceV1, [
        zwp_primary_selection_device_v1::EVT_DATA_OFFER_OPCODE => (zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()),
    ]);
}

impl Dispatch<zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1, ()>
    for WaylandClientStatePtr
{
    fn event(
        this: &mut Self,
        _data_offer: &zwp_primary_selection_offer_v1::ZwpPrimarySelectionOfferV1,
        event: zwp_primary_selection_offer_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let mut state = client.borrow_mut();

        if let zwp_primary_selection_offer_v1::Event::Offer { mime_type } = event
            && let Some(offer) = state.primary_data_offer.as_mut()
        {
            offer.add_mime_type(mime_type);
        }
    }
}

impl Dispatch<zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1, ()>
    for WaylandClientStatePtr
{
    fn event(
        this: &mut Self,
        selection_source: &zwp_primary_selection_source_v1::ZwpPrimarySelectionSourceV1,
        event: zwp_primary_selection_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let client = this.get_client();
        let state = client.borrow_mut();

        match event {
            zwp_primary_selection_source_v1::Event::Send { mime_type, fd } => {
                state.clipboard.send_primary(mime_type, fd);
            }
            zwp_primary_selection_source_v1::Event::Cancelled => {
                selection_source.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgWmDialogV1, ()> for WaylandClientStatePtr {
    fn event(
        _: &mut Self,
        _: &XdgWmDialogV1,
        _: <XdgWmDialogV1 as Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgDialogV1, ()> for WaylandClientStatePtr {
    fn event(
        _state: &mut Self,
        _proxy: &XdgDialogV1,
        _event: <XdgDialogV1 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qhandle: &QueueHandle<Self>,
    ) {
    }
}

fn main_loop_turn_around(mut dispatch: impl FnMut() + 'static) -> Box<dyn FnMut()> {
    Box::new(move || {
        let _turn = gpui::main_loop::main_loop_turn();
        dispatch();
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    #[test]
    fn each_direct_display_dispatch_from_the_host_is_one_main_loop_turn() {
        let turns = crate::linux::main_loop_phases::observed::watch();
        let ran = std::rc::Rc::new(Cell::new(0));
        let mut dispatch = super::main_loop_turn_around({
            let ran = ran.clone();
            move || ran.set(ran.get() + 1)
        });
        dispatch();
        assert_eq!((ran.get(), turns.since()), (1, (1, 1)));
        dispatch();
        assert_eq!((ran.get(), turns.since()), (2, (2, 2)));
    }

    use super::*;
    use smallvec::SmallVec;

    struct SeatProbe;

    delegate_noop!(SeatProbe: ignore wl_registry::WlRegistry);
    delegate_noop!(SeatProbe: ignore wl_seat::WlSeat);
    delegate_noop!(SeatProbe: ignore wl_data_device_manager::WlDataDeviceManager);
    delegate_noop!(SeatProbe: ignore zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1);

    delegate_noop!(SeatProbe: ignore wl_compositor::WlCompositor);
    delegate_noop!(SeatProbe: ignore wl_surface::WlSurface);
    delegate_noop!(SeatProbe: ignore xdg_activation_v1::XdgActivationV1);

    #[test]
    fn a_forwarded_token_activates_the_target_surface_without_minting_another() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue::<SeatProbe>();
        let qh = queue.handle();
        let registry = connection.display().get_registry(&qh, ());
        let compositor: wl_compositor::WlCompositor = registry.bind(1, 1, &qh, ());
        let activation: xdg_activation_v1::XdgActivationV1 = registry.bind(2, 1, &qh, ());
        let surface = compositor.create_surface(&qh, ());
        connection.flush().unwrap();
        requests_sent(&mut server);
        activate_surface(None, "ignored".into(), &surface);
        activate_surface(Some(&activation), "outside".into(), &surface);
        connection.flush().unwrap();
        assert_eq!(
            request_bytes(&mut server),
            activate_request(&activation, b"outside\0", &surface)
        );
    }

    #[test]
    fn the_launch_token_waits_for_the_first_window_that_asks_for_focus() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue::<SeatProbe>();
        let qh = queue.handle();
        let registry = connection.display().get_registry(&qh, ());
        let compositor: wl_compositor::WlCompositor = registry.bind(1, 1, &qh, ());
        let activation: xdg_activation_v1::XdgActivationV1 = registry.bind(2, 1, &qh, ());
        let behind = compositor.create_surface(&qh, ());
        let front = compositor.create_surface(&qh, ());
        connection.flush().unwrap();
        requests_sent(&mut server);
        let mut launch = Some(String::from("started"));
        activate_launch_surface(&mut launch, false, Some(&activation), &behind);
        activate_launch_surface(&mut launch, true, Some(&activation), &front);
        activate_launch_surface(&mut launch, true, Some(&activation), &behind);
        connection.flush().unwrap();
        assert_eq!(
            request_bytes(&mut server),
            activate_request(&activation, b"started\0", &front)
        );
    }

    fn activate_request(
        activation: &xdg_activation_v1::XdgActivationV1,
        token: &[u8; 8],
        surface: &wl_surface::WlSurface,
    ) -> Vec<u8> {
        let mut expected = Vec::new();
        for word in [activation.id().protocol_id(), (24 << 16) | 2, 8] {
            expected.extend_from_slice(&word.to_ne_bytes());
        }
        expected.extend_from_slice(token);
        expected.extend_from_slice(&surface.id().protocol_id().to_ne_bytes());
        expected
    }

    fn request_bytes(server: &mut std::os::unix::net::UnixStream) -> Vec<u8> {
        use std::io::Read as _;
        server.set_nonblocking(true).unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match server.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => bytes.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) => panic!("reading the client's requests: {error}"),
            }
        }
        bytes
    }

    fn requests_sent(server: &mut std::os::unix::net::UnixStream) -> Vec<(u32, u32)> {
        let bytes = request_bytes(server);
        let word = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap());
        let mut requests = Vec::new();
        let mut at = 0;
        while at + 8 <= bytes.len() {
            let header = word(at + 4);
            requests.push((word(at), header & 0xffff));
            at += (header >> 16) as usize;
        }
        requests
    }

    #[test]
    fn an_outside_drop_waits_for_escape_and_ignores_a_previous_drags_sync() {
        let (client, _server) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue::<WaylandClientStatePtr>();
        let sync = || connection.display().sync(&queue.handle(), DropSync);
        let stale = sync();
        for escape in [false, true] {
            let (send, mut receive) = oneshot::channel();
            let done = sync();
            let mut pending = Some(OutsideDrop {
                sync: done.clone(),
                send,
            });
            finish_outside_drop(&mut pending, &stale);
            assert!(receive.try_recv().unwrap().is_none());
            if escape {
                pending.take();
            }
            finish_outside_drop(&mut pending, &done);
            assert!(pending.is_none());
            if escape {
                assert!(receive.try_recv().is_err());
            } else {
                assert!(matches!(receive.try_recv(), Ok(Some(None))));
            }
        }
    }

    #[test]
    fn a_shared_host_display_leaves_the_seat_to_chromiums_data_device() {
        const GET_DATA_DEVICE: u32 = 1;
        const GET_PRIMARY_DEVICE: u32 = 1;
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let probe_queue = connection.new_event_queue::<SeatProbe>();
        let probe = probe_queue.handle();
        let registry = connection.display().get_registry(&probe, ());
        let seat: wl_seat::WlSeat = registry.bind(1, 9, &probe, ());
        let data_devices: wl_data_device_manager::WlDataDeviceManager =
            registry.bind(2, 3, &probe, ());
        let primary_devices: zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1 =
            registry.bind(3, 1, &probe, ());
        connection.flush().unwrap();
        requests_sent(&mut server);
        let gpui_queue = connection.new_event_queue::<WaylandClientStatePtr>();
        let qh = gpui_queue.handle();

        let shared = seat_selection_devices(
            true,
            Some(&data_devices),
            Some(&primary_devices),
            &seat,
            &qh,
        );
        connection.flush().unwrap();
        assert_eq!(
            requests_sent(&mut server),
            Vec::new(),
            "GPUI on Chromium's display makes no second wl_data_device or primary selection device: mutter keeps only a client's last one and Hyprland only its first (#8794)"
        );
        assert!(shared.0.is_none() && shared.1.is_none());

        let own = seat_selection_devices(
            false,
            Some(&data_devices),
            Some(&primary_devices),
            &seat,
            &qh,
        );
        connection.flush().unwrap();
        assert!(own.0.is_some() && own.1.is_some());
        assert_eq!(
            requests_sent(&mut server),
            vec![
                (data_devices.id().protocol_id(), GET_DATA_DEVICE),
                (primary_devices.id().protocol_id(), GET_PRIMARY_DEVICE),
            ]
        );
    }

    #[derive(Default)]
    struct ClipboardHost {
        images: RefCell<Vec<(String, Vec<u8>, Option<String>)>>,
        written: RefCell<Vec<String>>,
    }

    impl crate::linux::HostLoop for ClipboardHost {
        fn watch_fd(
            &self,
            _fd: std::os::fd::RawFd,
            _interest: crate::linux::FdInterest,
            _callback: Box<dyn FnMut()>,
        ) -> anyhow::Result<crate::linux::HostWatch> {
            Ok(crate::linux::HostWatch(0))
        }

        fn unwatch(&self, _watch: crate::linux::HostWatch) {}

        fn post_task(&self, _delay: Duration, _task: Box<dyn FnOnce()>) {}

        fn request_quit(&self) {}

        fn write_clipboard_image(
            &self,
            mime: &str,
            bytes: &[u8],
            text: Option<String>,
            done: Box<dyn FnOnce(bool)>,
        ) -> bool {
            self.images
                .borrow_mut()
                .push((mime.to_owned(), bytes.to_vec(), text));
            done(true);
            true
        }

        fn write_clipboard_text(&self, text: String, done: Box<dyn FnOnce(bool)>) -> bool {
            done(true);
            self.written.borrow_mut().push(text);
            true
        }
    }

    #[test]
    fn a_shared_host_display_copies_through_the_host_that_owns_the_data_device() {
        let host = ClipboardHost::default();
        let write = |item: &gpui::ClipboardItem| {
            write_clipboard_through_host(&host, item, Box::new(|written| assert!(written)))
        };
        let text = gpui::ClipboardItem::new_string("https://ardia.dev/".to_owned());
        assert!(write(&text));
        let png = gpui::Image::from_bytes(gpui::ImageFormat::Png, vec![0, 255, 1]);
        let mut item = gpui::ClipboardItem::new_image(&png);
        assert!(write(&item));
        item.entries.insert(0, text.entries[0].clone());
        assert!(write(&item));
        assert_eq!(
            *host.written.borrow(),
            vec!["https://ardia.dev/".to_owned()]
        );
        assert_eq!(
            *host.images.borrow(),
            vec![
                ("image/png".to_owned(), png.bytes.clone(), None),
                ("image/png".to_owned(), png.bytes.clone(), text.text()),
            ]
        );
    }

    #[test]
    fn any_raw_press_outside_gpui_breaks_the_click_sequence_even_with_an_unmapped_button() {
        const BTN_TASK: u32 = 0x117;
        assert_eq!(linux_button_to_gpui(BTN_TASK), None);
        let start = Instant::now();
        let at = point(px(40.0), px(10.0));
        let soon = start + Duration::from_millis(100);
        let mut clicks = ClickCount::new(start);
        assert_eq!(clicks.press(MouseButton::Left, at, start), 1);
        note_raw_press(&mut clicks, false, wl_pointer::ButtonState::Released);
        note_raw_press(&mut clicks, true, wl_pointer::ButtonState::Pressed);
        assert_eq!(clicks.press(MouseButton::Left, at, soon), 2);
        let mut clicks = ClickCount::new(start);
        assert_eq!(clicks.press(MouseButton::Left, at, start), 1);
        note_raw_press(&mut clicks, false, wl_pointer::ButtonState::Pressed);
        assert_eq!(clicks.press(MouseButton::Left, at, soon), 1);
    }

    fn repeat_of(keycode: u32, target: RepeatTarget) -> (KeyRepeat, u64, xkb::Keycode) {
        let keycode = xkb::Keycode::from(keycode);
        let mut repeat = KeyRepeat {
            characters_per_second: 25,
            delay: Duration::from_millis(400),
            current_id: 0,
            current_keycode: None,
            target: None,
        };
        let id = repeat.key_event(true, keycode);
        assert!(repeat.start(id, keycode, target));
        assert!(repeat.is_current(id, keycode, target));
        (repeat, id, keycode)
    }

    const BOTH_TARGETS: [RepeatTarget; 2] = [RepeatTarget::Window, RepeatTarget::Page];

    #[derive(Default)]
    struct PostedTasks(RefCell<Vec<(Duration, Box<dyn FnOnce()>)>>);

    impl crate::linux::HostLoop for PostedTasks {
        fn watch_fd(
            &self,
            _fd: std::os::fd::RawFd,
            _interest: crate::linux::FdInterest,
            _callback: Box<dyn FnMut()>,
        ) -> anyhow::Result<crate::linux::HostWatch> {
            Ok(crate::linux::HostWatch(0))
        }

        fn unwatch(&self, _watch: crate::linux::HostWatch) {}

        fn post_task(&self, delay: Duration, task: Box<dyn FnOnce()>) {
            self.0.borrow_mut().push((delay, task));
        }

        fn request_quit(&self) {}
    }

    fn run_posted(host: &PostedTasks) -> Vec<Duration> {
        let mut delays = Vec::new();
        loop {
            let next = host.0.borrow_mut().pop();
            let Some((delay, task)) = next else {
                break;
            };
            delays.push(delay);
            task();
        }
        delays
    }

    fn counting_tick(ticks: &Rc<Cell<u32>>, stop_after: u32) -> Box<dyn FnMut() -> bool> {
        let ticks = ticks.clone();
        Box::new(move || {
            ticks.set(ticks.get() + 1);
            ticks.get() < stop_after
        })
    }

    #[test]
    fn an_attached_page_repeat_runs_on_host_tasks_until_its_press_ends() {
        let host = Rc::new(PostedTasks::default());
        let ticks = Rc::new(Cell::new(0));
        post_repeating(
            host.clone(),
            Duration::from_millis(400),
            Duration::from_millis(40),
            counting_tick(&ticks, 3),
        );
        assert_eq!(
            run_posted(&host),
            [
                Duration::from_millis(400),
                Duration::from_millis(40),
                Duration::from_millis(40)
            ]
        );
        assert_eq!(ticks.get(), 3);
    }

    #[test]
    fn an_attached_browser_control_key_repeat_runs_on_host_tasks_not_calloop_timers() {
        let mut event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let host = Rc::new(PostedTasks::default());
        let ticks = Rc::new(Cell::new(0));
        assert!(schedule_repeat(
            Some(host.clone()),
            &event_loop.handle(),
            Duration::from_millis(1),
            Duration::from_millis(1),
            counting_tick(&ticks, 3),
        ));
        for _ in 0..5 {
            event_loop
                .dispatch(Some(Duration::from_millis(5)), &mut ())
                .unwrap();
        }
        assert_eq!(ticks.get(), 0);
        assert_eq!(
            run_posted(&host),
            [
                Duration::from_millis(1),
                Duration::from_millis(1),
                Duration::from_millis(1)
            ]
        );
        assert_eq!(ticks.get(), 3);
    }

    #[test]
    fn an_attached_frame_retry_runs_on_a_host_task_not_a_calloop_timer() {
        let mut event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let host = Rc::new(PostedTasks::default());
        let fired = Rc::new(Cell::new(None));
        let seen = fired.clone();
        let before = Instant::now();
        assert!(schedule_once(
            Some(host.clone()),
            &event_loop.handle(),
            Duration::from_millis(1),
            Box::new(move |deadline| seen.set(Some(deadline))),
        ));
        for _ in 0..5 {
            event_loop
                .dispatch(Some(Duration::from_millis(5)), &mut ())
                .unwrap();
        }
        assert_eq!(fired.get(), None);
        assert_eq!(run_posted(&host), [Duration::from_millis(1)]);
        let deadline = fired.get().expect("the retry ran on the host task");
        assert!(deadline >= before + Duration::from_millis(1));
    }

    #[test]
    fn a_standalone_frame_retry_runs_once_on_a_calloop_timer() {
        let mut event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let fired = Rc::new(Cell::new(0));
        let seen = fired.clone();
        assert!(schedule_once(
            None,
            &event_loop.handle(),
            Duration::from_millis(1),
            Box::new(move |_| seen.set(seen.get() + 1)),
        ));
        for _ in 0..40 {
            event_loop
                .dispatch(Some(Duration::from_millis(5)), &mut ())
                .unwrap();
        }
        assert_eq!(fired.get(), 1);
    }

    #[test]
    fn a_standalone_key_repeat_runs_on_calloop_timers() {
        let mut event_loop = calloop::EventLoop::<()>::try_new().unwrap();
        let ticks = Rc::new(Cell::new(0));
        assert!(schedule_repeat(
            None,
            &event_loop.handle(),
            Duration::from_millis(1),
            Duration::from_millis(1),
            counting_tick(&ticks, 3),
        ));
        for _ in 0..200 {
            if ticks.get() >= 3 {
                break;
            }
            event_loop
                .dispatch(Some(Duration::from_millis(5)), &mut ())
                .unwrap();
        }
        assert_eq!(ticks.get(), 3);
    }

    const SHIFT: xkb::ModMask = 1 << 0;
    const CAPS_LOCK: xkb::ModMask = 1 << 1;

    fn keyboard(mods: xkb::ModMask, layout: xkb::LayoutIndex) -> EffectiveKeyboard {
        EffectiveKeyboard { mods, layout }
    }

    #[test]
    fn a_key_repeat_ends_when_modifiers_capslock_or_layout_change() {
        let plain = keyboard(0, 0);
        assert!(!keyboard_state_changed(plain, plain));
        assert!(keyboard_state_changed(plain, keyboard(SHIFT, 0)));
        assert!(keyboard_state_changed(plain, keyboard(CAPS_LOCK, 0)));
        assert!(keyboard_state_changed(plain, keyboard(0, 1)));
        for target in BOTH_TARGETS {
            let (mut repeat, id, keycode) = repeat_of(21, target);
            repeat.stop();
            assert!(!repeat.is_current(id, keycode, target));
        }
    }

    #[test]
    fn releasing_a_real_xkb_mod5_ends_an_active_repeat_though_gpui_modifiers_stay_the_same() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "",
            "pc105",
            "us",
            "",
            None,
            KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("test keymap should compile");
        let mod5_index = keymap.mod_get_index("Mod5");
        assert_ne!(mod5_index, xkb::MOD_INVALID);
        let mod5: xkb::ModMask = 1 << mod5_index;
        for target in BOTH_TARGETS {
            let mut keymap_state = xkb::State::new(&keymap);
            let mut repeat = KeyRepeat {
                characters_per_second: 25,
                delay: Duration::from_millis(400),
                current_id: 0,
                current_keycode: None,
                target: None,
            };
            update_keyboard_modifiers(&mut keymap_state, &mut repeat, mod5, 0, 0, 0);
            let gpui_while_held = modifiers_from_xkb(&keymap_state);
            let keycode = xkb::Keycode::from(24u32);
            let id = repeat.key_event(true, keycode);
            assert!(repeat.start(id, keycode, target));
            update_keyboard_modifiers(&mut keymap_state, &mut repeat, 0, 0, 0, 0);
            assert_eq!(modifiers_from_xkb(&keymap_state), gpui_while_held);
            assert!(!repeat.is_current(id, keycode, target));
        }
    }

    #[test]
    fn pressing_right_shift_while_shift_arrow_repeats_in_a_browser_control_ends_the_repeat() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "",
            "pc105",
            "us",
            "",
            None,
            KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("test keymap should compile");
        let left_shift = xkb::Keycode::from(50u32);
        let right_shift = xkb::Keycode::from(62u32);
        let right_arrow = xkb::Keycode::from(114u32);
        let mut keymap_state = xkb::State::new(&keymap);
        let shift: xkb::ModMask = 1 << keymap.mod_get_index(xkb::MOD_NAME_SHIFT);
        let mut repeat = KeyRepeat {
            characters_per_second: 25,
            delay: Duration::from_millis(400),
            current_id: 0,
            current_keycode: None,
            target: None,
        };
        let pressed = wl_keyboard::KeyState::Pressed;
        let left_shift_press = plan_key_event(&mut repeat, &keymap_state, pressed, left_shift);
        assert!(left_shift_press.modifier);
        update_keyboard_modifiers(&mut keymap_state, &mut repeat, shift, 0, 0, 0);
        let arrow_press = plan_key_event(&mut repeat, &keymap_state, pressed, right_arrow);
        assert!(!arrow_press.modifier);
        let id = arrow_press.repeat_id;
        assert!(repeat.start(id, right_arrow, RepeatTarget::Window));
        let held = effective_keyboard(&keymap_state);
        let right_shift_press = plan_key_event(&mut repeat, &keymap_state, pressed, right_shift);
        assert!(right_shift_press.modifier);
        update_keyboard_modifiers(&mut keymap_state, &mut repeat, shift, 0, 0, 0);
        assert_eq!(effective_keyboard(&keymap_state), held);
        assert!(!repeat.is_current(id, right_arrow, RepeatTarget::Window));
    }

    const XKB_V1: WEnum<wl_keyboard::KeymapFormat> = WEnum::Value(wl_keyboard::KeymapFormat::XkbV1);
    const TEST_KEYMAP: &str = "xkb_keymap {
    xkb_keycodes \"gpui\" { <AC01> = 38; };
    xkb_types \"gpui\" { type \"TWO_LEVEL\" { modifiers = Shift; map[Shift] = Level2; }; };
    xkb_compat \"gpui\" { };
    xkb_symbols \"gpui\" { key <AC01> { type = \"TWO_LEVEL\", [ a, A ] }; };
};\0";

    fn keymap_file(contents: &str) -> OwnedFd {
        use std::io::Write as _;

        let mut file = tempfile::tempfile().expect("keymap file");
        file.write_all(contents.as_bytes()).expect("write keymap");
        file.into()
    }

    #[test]
    fn modifiers_before_keymap_apply_to_the_first_key() {
        let (mut repeat, ..) = repeat_of(21, RepeatTarget::Window);
        let mut keymap = WaylandKeymap::default();
        let shift = ModifierMask {
            depressed: SHIFT,
            ..Default::default()
        };
        assert!(!keymap.set_modifiers(ModifierMask::default(), &mut repeat));
        assert!(!keymap.set_modifiers(shift, &mut repeat));
        assert!(keymap.state.is_none());

        keymap
            .load(
                XKB_V1,
                keymap_file(TEST_KEYMAP),
                TEST_KEYMAP.len() as u32,
                &mut repeat,
            )
            .expect("load keymap");
        let state = keymap.state.as_ref().expect("ready for input");
        let key = keystroke_from_xkb(state, modifiers_from_xkb(state), Keycode::from(38u32));
        assert!(key.modifiers.shift);
        assert_eq!(key.key_char.as_deref(), Some("A"));
    }

    #[test]
    fn unusable_keymap_disables_input_until_replaced() {
        let mut keymap = WaylandKeymap::default();
        let load = |keymap: &mut WaylandKeymap, format, text: &str| {
            let (mut repeat, id, keycode) = repeat_of(21, RepeatTarget::Window);
            let loaded = keymap.load(format, keymap_file(text), text.len() as u32, &mut repeat);
            assert!(!repeat.is_current(id, keycode, RepeatTarget::Window));
            loaded
        };
        load(&mut keymap, XKB_V1, TEST_KEYMAP).expect("initial keymap");
        let (mut repeat, ..) = repeat_of(21, RepeatTarget::Window);
        let shift = ModifierMask {
            depressed: SHIFT,
            ..Default::default()
        };
        keymap.set_modifiers(shift, &mut repeat);
        for (format, text) in [
            (
                WEnum::Value(wl_keyboard::KeymapFormat::NoKeymap),
                TEST_KEYMAP,
            ),
            (WEnum::Unknown(99), TEST_KEYMAP),
            (XKB_V1, "invalid\0"),
            (XKB_V1, ""),
        ] {
            assert!(keymap.held().0.shift);
            assert!(load(&mut keymap, format, text).is_err());
            assert!(keymap.state.is_none());
            assert_eq!(keymap.held(), (Modifiers::none(), Capslock::default()));
            load(&mut keymap, XKB_V1, TEST_KEYMAP).expect("replacement keymap");
            assert!(keymap.held().0.shift);
        }
    }

    #[test]
    fn rejects_keymap_larger_than_its_file() {
        let context = new_xkb_context().expect("xkb context");
        let fd = keymap_file(TEST_KEYMAP);
        assert!(keymap_from_fd(&context, fd, TEST_KEYMAP.len() + 1).is_err());
    }

    #[test]
    fn a_new_keymap_ends_every_repeat_held_under_the_old_one() {
        for target in BOTH_TARGETS {
            let (mut repeat, id, keycode) = repeat_of(21, target);
            repeat.keymap_replaced();
            assert!(!repeat.is_current(id, keycode, target));
            assert_eq!(repeat.current_keycode, None);
        }
    }

    #[test]
    fn releasing_another_key_keeps_a_repeat_but_its_own_release_or_a_press_ends_it() {
        let other_key = xkb::Keycode::from(38u32);
        for target in BOTH_TARGETS {
            let (mut repeat, id, keycode) = repeat_of(21, target);
            repeat.key_event(false, other_key);
            assert!(repeat.is_current(id, keycode, target));
            repeat.key_event(false, keycode);
            assert!(!repeat.is_current(id, keycode, target));
            let (mut repeat, id, keycode) = repeat_of(21, target);
            repeat.key_event(true, other_key);
            assert!(!repeat.is_current(id, keycode, target));
        }
    }

    #[test]
    fn a_repeat_rate_of_zero_ends_a_repeat_and_starts_none() {
        for target in BOTH_TARGETS {
            let (mut repeat, id, keycode) = repeat_of(21, target);
            repeat.set_rate(0, Duration::from_millis(400));
            assert!(!repeat.is_current(id, keycode, target));
            let next = repeat.key_event(true, keycode);
            assert!(!repeat.start(next, keycode, target));
        }
    }

    #[test]
    fn stopping_with_no_repeat_running_leaves_the_repeat_id_alone() {
        let mut repeat = KeyRepeat {
            characters_per_second: 25,
            delay: Duration::from_millis(400),
            current_id: 7,
            current_keycode: None,
            target: None,
        };
        repeat.stop();
        repeat.set_rate(0, Duration::from_millis(400));
        assert_eq!(repeat.current_id, 7);
    }

    #[test]
    fn a_shortcut_the_app_uses_over_a_page_repeats_until_released_refocused_or_left() {
        let page = RepeatTarget::Page;
        assert!(repeat_continues(page, true, true, true));
        assert!(!repeat_continues(page, false, true, true));
        assert!(!repeat_continues(page, true, false, true));
        assert!(!repeat_continues(page, true, true, false));
    }

    #[test]
    fn a_browser_control_key_repeats_until_released_or_a_page_takes_the_keyboard() {
        let window = RepeatTarget::Window;
        assert!(repeat_continues(window, true, false, true));
        assert!(!repeat_continues(window, false, false, true));
        assert!(!repeat_continues(window, true, true, true));
    }

    #[test]
    fn a_key_the_chrome_takes_right_after_it_takes_the_keyboard_back_is_claimed_from_the_page() {
        let batch = [
            (true, true, true, false, true, false),
            (false, true, true, false, false, true),
            (false, true, true, false, false, true),
            (false, true, false, false, false, true),
            (false, true, true, true, false, true),
        ];
        let claimed: Vec<bool> = batch
            .iter()
            .map(|&(page, pages, pressed, modifier, used, moved)| {
                claims_key(page, pages, pressed, modifier, used, moved)
            })
            .collect();
        assert_eq!(claimed, vec![true, true, true, false, false]);
    }

    #[test]
    fn a_page_giving_back_the_keyboard_waits_for_the_host_to_release_its_text_input() {
        assert!(ime_waits_for_host_turn(true));
        assert!(!ime_waits_for_host_turn(false));
    }

    #[test]
    fn ime_sync_waits_for_active_entered_window_without_page_or_pending_release() {
        assert!(should_sync_ime_for_window(true, false, false, true));
        assert!(!should_sync_ime_for_window(false, false, false, true));
        assert!(!should_sync_ime_for_window(true, true, false, true));
        assert!(!should_sync_ime_for_window(true, false, true, true));
        assert!(!should_sync_ime_for_window(true, false, false, false));
    }

    #[test]
    fn text_input_leave_ignores_a_stale_surface_but_honors_a_destroyed_one() {
        assert!(text_input_leave_matches(None, Some(&1u32)));
        assert!(text_input_leave_matches(Some(&1u32), Some(&1u32)));
        assert!(!text_input_leave_matches(Some(&2u32), Some(&1u32)));
        assert!(text_input_leave_matches(Some(&2u32), None));
    }

    #[test]
    fn keys_a_page_keeps_or_a_window_without_pages_never_claim() {
        assert!(!claims_key(true, true, true, false, false, false));
        assert!(!claims_key(false, false, true, false, false, false));
        assert!(!claims_key(true, true, false, false, true, false));
    }

    #[test]
    fn typing_after_a_click_moves_the_keyboard_to_another_page_in_the_same_batch_is_claimed() {
        let before_click = claims_key(true, true, true, false, false, false);
        let after_click_on_page_b = claims_key(true, true, true, false, false, true);
        let release_after_click = claims_key(true, true, false, false, false, true);
        let modifier_after_click = claims_key(true, true, true, true, false, true);
        assert!(!before_click);
        assert!(after_click_on_page_b);
        assert!(!release_after_click);
        assert!(!modifier_after_click);
        assert!(!claims_key(true, true, true, false, false, false));
    }

    #[test]
    fn one_libwayland_client_mapped_in_many_segments_counts_once() {
        let maps = "\
7f00-7f10 r--p 00000000 08:01 4242 /opt/ardia/lib/ardia/libwayland-client.so.0
7f10-7f20 r-xp 00010000 08:01 4242 /opt/ardia/lib/ardia/libwayland-client.so.0
7f20-7f30 rw-p 00000000 00:00 0
7f30-7f40 r-xp 00000000 08:01 77 /usr/lib/x86_64-linux-gnu/libwayland-cursor.so.0.22.0
7f40-7f50 r-xp 00000000 08:01 78 /usr/lib/x86_64-linux-gnu/libwayland-egl.so.1
";
        assert_eq!(
            mapped_wayland_clients(maps),
            vec!["/opt/ardia/lib/ardia/libwayland-client.so.0".to_owned()]
        );
    }

    #[test]
    fn a_second_libwayland_client_is_reported() {
        let maps = "\
7f00-7f10 r-xp 00000000 08:01 4242 /opt/ardia/lib/ardia/libwayland-client.so.0
7f10-7f20 r-xp 00000000 08:01 99 /usr/lib/x86_64-linux-gnu/libwayland-client.so.0.22.0
7f20-7f30 r-xp 00000000 08:01 100 /tmp/with space/libwayland-client.so.0
";
        assert_eq!(
            mapped_wayland_clients(maps),
            vec![
                "/opt/ardia/lib/ardia/libwayland-client.so.0".to_owned(),
                "/usr/lib/x86_64-linux-gnu/libwayland-client.so.0.22.0".to_owned(),
                "/tmp/with space/libwayland-client.so.0".to_owned(),
            ]
        );
        assert!(mapped_wayland_clients("garbage\n\n").is_empty());
    }

    #[test]
    fn output_size_follows_rotation_even_when_only_geometry_changes() {
        use wl_output::Transform;
        let mode = size(DevicePixels(1920), DevicePixels(1080));
        let rotated = size(mode.height, mode.width);
        let mut output = InProgressOutput {
            position: Some(Point::default()),
            size: Some(mode),
            ..Default::default()
        };
        for (transform, expected) in [
            (Transform::Normal, mode),
            (Transform::_90, rotated),
            (Transform::_180, mode),
            (Transform::_270, rotated),
            (Transform::Flipped, mode),
            (Transform::Flipped90, rotated),
            (Transform::Flipped180, mode),
            (Transform::Flipped270, rotated),
        ] {
            output.transform = Some(transform);
            assert_eq!(output.complete().unwrap().bounds.size, expected);
        }
    }

    #[test]
    fn rejects_required_globals_below_supported_versions() {
        assert!(wl_seat_version(4).is_err());
        assert!(wl_output_version(1).is_err());
        assert_eq!(wl_seat_version(5).expect("minimum seat version"), 5);
        assert_eq!(wl_output_version(2).expect("minimum output version"), 2);
    }

    #[derive(Clone)]
    struct FakeDataOffer {
        name: &'static str,
        told: Rc<RefCell<Vec<bool>>>,
        finished: Rc<Cell<bool>>,
        destroyed: Rc<Cell<bool>>,
    }

    impl FakeDataOffer {
        fn new(name: &'static str) -> Self {
            Self {
                name,
                told: Rc::default(),
                finished: Rc::new(Cell::new(false)),
                destroyed: Rc::new(Cell::new(false)),
            }
        }
    }

    impl FileDragDataOffer for FakeDataOffer {
        fn accept(&self, _: u32, kind: Option<&str>) {
            self.told.borrow_mut().push(kind.is_some());
        }

        fn finish(&self) {
            self.finished.set(true);
        }

        fn destroy(&self) {
            self.destroyed.set(true);
        }
    }

    impl crate::linux::wayland::clipboard::ReceiveData for FakeDataOffer {
        fn receive_data(&self, _: String, _: BorrowedFd<'_>) {}
    }

    fn drag_state() -> DragState<FakeDataOffer, &'static str> {
        DragState {
            data_offer: None,
            window: None,
            position: Point::default(),
            uri_read_generation: 0,
            reading: false,
            dropped: false,
            kind: None,
            accepted: false,
            settling: None,
        }
    }

    fn complete_drag_uri_read(
        drag: &mut DragState<FakeDataOffer, &'static str>,
        generation: u64,
        window: &'static str,
    ) -> Vec<(&'static str, PlatformInput)> {
        let paths = SmallVec::from_vec(vec![PathBuf::from("/tmp/file")]);
        let payload = DroppedPayload::Paths(gpui::ExternalPaths(paths));
        drag.complete_uri_read(generation, window, Some(payload))
    }

    fn record_entered(
        inputs: impl IntoIterator<Item = (&'static str, PlatformInput)>,
        entered_windows: &mut Vec<&'static str>,
    ) {
        for (window, input) in inputs {
            if let PlatformInput::FileDrop(FileDropEvent::Entered { .. }) = input {
                entered_windows.push(window);
            }
        }
    }

    #[test]
    fn motion_during_uri_read_updates_enter_and_drop_positions() {
        let mut drag = drag_state();
        let start = point(px(120.), px(180.));
        let (generation, _) = drag.handle_enter(start, FakeDataOffer::new("A"));
        let latest = point(px(460.), px(180.));
        assert!(drag.handle_motion(latest).is_none());

        let entered = complete_drag_uri_read(&mut drag, generation, "window A");
        let [(_, PlatformInput::FileDrop(FileDropEvent::Entered { position, .. }))] = &entered[..]
        else {
            panic!("expected enter after the file list arrived");
        };
        assert_eq!(*position, latest);
        let Some((_, PlatformInput::FileDrop(FileDropEvent::Submit { position }))) =
            drag.handle_drop()
        else {
            panic!("expected a drop");
        };
        assert_eq!(position, latest);
    }

    #[test]
    fn a_drop_is_finished_only_after_an_accepted_offer_was_taken() {
        for over in [[true, true], [true, false], [false, true], [false, false]] {
            for taken in [true, false] {
                let mut drag = drag_state();
                let data_offer = FakeDataOffer::new("A");
                let (generation, _) = drag.handle_enter(Point::default(), data_offer.clone());
                drag.wants(1, Some(URI_LIST));
                complete_drag_uri_read(&mut drag, generation, "window A");
                for answer in over {
                    drag.answer(1, answer);
                }
                let mut told = vec![true];
                told.extend(over);
                told.dedup();
                assert_eq!(*data_offer.told.borrow(), told);

                assert!(drag.handle_drop().is_some());
                assert!(!data_offer.finished.get() && !data_offer.destroyed.get());
                drag.settle(taken);
                assert_eq!(data_offer.finished.get(), taken && over[1]);
                assert!(data_offer.destroyed.get());
            }
        }
    }

    #[test]
    fn a_dragged_link_enters_as_items_and_a_file_as_a_path() {
        let mut offer = DataOffer::new(FakeDataOffer::new("A"));
        for kind in ["text/html", "UTF8_STRING", "text/x-moz-url"] {
            offer.add_mime_type(kind.to_owned());
        }
        assert_eq!(offer.drop_reader().wanted(), Some("text/x-moz-url"));
        let entered = |payload| {
            let mut drag = drag_state();
            let (generation, _) = drag.handle_enter(Point::default(), FakeDataOffer::new("A"));
            let inputs = drag.complete_uri_read(generation, "window A", Some(payload));
            match inputs.into_iter().next() {
                Some((_, PlatformInput::FileDrop(event))) => event,
                _ => panic!("the drag didn't enter"),
            }
        };
        let link = gpui::ExternalItems {
            urls: vec!["https://a.test/".to_owned()],
            ..Default::default()
        };
        assert!(matches!(
            entered(DroppedPayload::Items(link.clone())),
            FileDropEvent::ItemsEntered { items, .. } if items == link
        ));
        assert!(matches!(
            entered(DroppedPayload::Paths(gpui::ExternalPaths(SmallVec::new()))),
            FileDropEvent::Entered { .. }
        ));
    }

    #[test]
    fn leave_discards_pending_drag_uri_read() {
        let mut drag = drag_state();
        let data_offer = FakeDataOffer::new("A");
        let (generation, _) = drag.handle_enter(Point::default(), data_offer.clone());
        let mut entered_windows = Vec::new();

        record_entered(drag.handle_leave(), &mut entered_windows);
        assert!(!drag.is_uri_read_current(generation));
        assert!(data_offer.destroyed.get(), "at once, not after the read");
        record_entered(
            complete_drag_uri_read(&mut drag, generation, "window A"),
            &mut entered_windows,
        );

        assert!(entered_windows.is_empty());
        assert!(data_offer.destroyed.get());
        assert!(drag.data_offer.is_none());
        assert!(drag.window.is_none());
    }

    #[test]
    fn every_order_of_a_wayland_drag_submits_a_drop_once_and_never_one_that_left() {
        #[derive(Clone, Copy, Debug)]
        enum Step {
            Enters,
            Moves,
            ReadsAll,
            ReadsNothing,
            EndsAnEarlierRead,
            Drops,
            Leaves,
        }
        const STEPS: [Step; 7] = [
            Step::Enters,
            Step::Moves,
            Step::ReadsAll,
            Step::ReadsNothing,
            Step::EndsAnEarlierRead,
            Step::Drops,
            Step::Leaves,
        ];
        struct Drag {
            generation: u64,
            offer: FakeDataOffer,
            reads: bool,
            useful: bool,
            dropped: bool,
            over: bool,
            entered: usize,
            submitted: usize,
        }
        const LENGTH: u32 = 6;
        for order in 0..STEPS.len().pow(LENGTH) * 2 {
            let taken = order % 2 == 0;
            let mut left = order / 2;
            let mut order: Vec<Step> = (0..LENGTH)
                .map(|_| {
                    let step = STEPS[left % STEPS.len()];
                    left /= STEPS.len();
                    step
                })
                .collect();
            order.push(Step::ReadsAll);
            let mut state = drag_state();
            let mut drags: Vec<Drag> = Vec::new();
            let mut exits = 0;
            for step in &order {
                let last = drags.len().wrapping_sub(1);
                let ended = match step {
                    Step::EndsAnEarlierRead => drags
                        .iter()
                        .take(last.min(drags.len()))
                        .position(|drag| drag.reads),
                    _ => drags.last().filter(|drag| drag.reads).map(|_| last),
                };
                let inputs: Vec<_> = match (step, ended) {
                    (Step::Enters, _) => {
                        if let Some(drag) = drags.last_mut() {
                            drag.over = true;
                        }
                        let offer = FakeDataOffer::new("A");
                        let (generation, left) =
                            state.handle_enter(Point::default(), offer.clone());
                        state.wants(1, Some(URI_LIST));
                        drags.push(Drag {
                            generation,
                            offer,
                            reads: true,
                            useful: false,
                            dropped: false,
                            over: false,
                            entered: 0,
                            submitted: 0,
                        });
                        left.into_iter().collect()
                    }
                    (Step::Moves, _) => {
                        drop(state.handle_motion(Point::default()));
                        Vec::new()
                    }
                    (Step::ReadsAll | Step::ReadsNothing | Step::EndsAnEarlierRead, Some(at)) => {
                        let useful = !matches!(step, Step::ReadsNothing);
                        let drag = &mut drags[at];
                        drag.reads = false;
                        drag.useful = useful && !drag.over;
                        let paths = gpui::ExternalPaths(SmallVec::new());
                        let payload = useful.then_some(DroppedPayload::Paths(paths));
                        state.complete_uri_read(drag.generation, "A", payload)
                    }
                    (Step::Drops, _) => {
                        if let Some(drag) = drags.last_mut().filter(|drag| !drag.over) {
                            drag.dropped = true;
                        }
                        state.handle_drop().into_iter().collect()
                    }
                    (Step::Leaves, _) => {
                        if let Some(drag) = drags.last_mut().filter(|drag| !drag.dropped) {
                            drag.over = true;
                        }
                        state.handle_leave().into_iter().collect()
                    }
                    _ => Vec::new(),
                };
                for (_, input) in inputs {
                    let drag = drags.last_mut().unwrap();
                    match input {
                        PlatformInput::FileDrop(FileDropEvent::Entered { .. }) => drag.entered += 1,
                        PlatformInput::FileDrop(FileDropEvent::Submit { .. }) => {
                            state.settle(taken);
                            drag.submitted += 1
                        }
                        PlatformInput::FileDrop(FileDropEvent::Exited) => exits += 1,
                        _ => {}
                    }
                }
            }
            let gone = |drag: &&Drag| drag.useful && drag.over && !drag.dropped;
            assert_eq!(exits, drags.iter().filter(gone).count(), "{order:?}");
            for drag in &drags {
                assert_eq!(drag.entered, usize::from(drag.useful), "{order:?}");
                let lands = drag.useful && drag.dropped;
                assert_eq!(drag.submitted, usize::from(lands), "{order:?}");
                assert_eq!(drag.offer.finished.get(), lands && taken, "{order:?}");
                if drag.over || drag.dropped && !drag.reads {
                    assert!(drag.offer.destroyed.get(), "{order:?}: the offer is let go");
                }
                if drag.over {
                    let asks_on = state.is_uri_read_current(drag.generation);
                    assert!(!asks_on, "{order:?}: nothing more is read");
                }
            }
        }
    }

    #[test]
    fn stale_completion_preserves_newer_drag_destination() {
        let mut drag = drag_state();
        let data_offer_a = FakeDataOffer::new("A");
        let (generation_a, _) = drag.handle_enter(Point::default(), data_offer_a.clone());
        let mut entered_windows = Vec::new();
        record_entered(drag.handle_leave(), &mut entered_windows);

        let data_offer_b = FakeDataOffer::new("B");
        let (generation_b, _) = drag.handle_enter(Point::default(), data_offer_b.clone());
        record_entered(
            complete_drag_uri_read(&mut drag, generation_b, "window B"),
            &mut entered_windows,
        );
        record_entered(
            complete_drag_uri_read(&mut drag, generation_a, "window A"),
            &mut entered_windows,
        );

        assert_eq!(entered_windows, ["window B"]);
        assert!(data_offer_a.destroyed.get());
        assert!(!data_offer_b.destroyed.get());
        assert_eq!(drag.data_offer.as_ref().map(|offer| offer.name), Some("B"));
        assert_eq!(drag.window, Some("window B"));
    }

    #[derive(Default)]
    struct FakeImeCursorRectangleSink {
        cursor_rectangles: RefCell<Vec<(i32, i32, i32, i32)>>,
        commit_count: Cell<usize>,
    }

    impl ImeCursorRectangleSink for FakeImeCursorRectangleSink {
        fn set_ime_cursor_rectangle(&self, x: i32, y: i32, width: i32, height: i32) {
            self.cursor_rectangles
                .borrow_mut()
                .push((x, y, width, height));
        }

        fn commit_ime_state(&self) {
            self.commit_count.set(self.commit_count.get() + 1);
        }
    }

    #[test]
    fn builds_terminated_uri_list_for_each_dragged_path() {
        let paths = FileDragPaths::new([
            (PathBuf::from("/tmp/first"), false),
            (PathBuf::from("/tmp/nested directory"), true),
        ]);

        assert_eq!(
            file_uri_list(&paths),
            "file:///tmp/first\r\nfile:///tmp/nested%20directory\r\n"
        );
    }

    #[test]
    fn skips_paths_that_have_no_file_url() {
        let paths = FileDragPaths::new([
            (PathBuf::from("relative/path"), false),
            (PathBuf::from("/tmp/absolute"), false),
        ]);

        assert_eq!(file_uri_list(&paths), "file:///tmp/absolute\r\n");
    }

    #[test]
    fn builds_empty_uri_list_without_convertible_paths() {
        assert!(file_uri_list(&FileDragPaths::default()).is_empty());
        assert!(
            file_uri_list(&FileDragPaths::new([(PathBuf::from("relative"), false)])).is_empty()
        );
    }

    fn ime_cursor_bounds(x: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(20.25)), size(px(1.0), px(18.75)))
    }

    #[test]
    fn caches_cursor_rectangle_committed_after_done() {
        let text_input = FakeImeCursorRectangleSink::default();
        let mut last_ime_cursor_rectangle = None;
        let initial_bounds = ime_cursor_bounds(10.0);
        let updated_bounds = ime_cursor_bounds(20.0);

        update_ime_cursor_rectangle(&text_input, &mut last_ime_cursor_rectangle, initial_bounds);
        set_ime_cursor_rectangle_after_done(
            &text_input,
            &mut last_ime_cursor_rectangle,
            updated_bounds,
            true,
        );
        update_ime_cursor_rectangle(&text_input, &mut last_ime_cursor_rectangle, updated_bounds);

        assert_eq!(text_input.commit_count.get(), 2);
        assert_eq!(text_input.cursor_rectangles.borrow().len(), 2);
    }

    #[test]
    fn skips_unchanged_cursor_rectangle_after_done() {
        let text_input = FakeImeCursorRectangleSink::default();
        let mut last_ime_cursor_rectangle = None;
        let bounds = ime_cursor_bounds(10.0);

        update_ime_cursor_rectangle(&text_input, &mut last_ime_cursor_rectangle, bounds);
        set_ime_cursor_rectangle_after_done(
            &text_input,
            &mut last_ime_cursor_rectangle,
            bounds,
            true,
        );

        assert_eq!(text_input.commit_count.get(), 1);
        assert_eq!(text_input.cursor_rectangles.borrow().len(), 1);
    }

    #[test]
    fn skips_cursor_rectangles_with_unchanged_protocol_coordinates() {
        let text_input = FakeImeCursorRectangleSink::default();
        let mut last_ime_cursor_rectangle = None;

        update_ime_cursor_rectangle(
            &text_input,
            &mut last_ime_cursor_rectangle,
            ime_cursor_bounds(10.25),
        );
        update_ime_cursor_rectangle(
            &text_input,
            &mut last_ime_cursor_rectangle,
            ime_cursor_bounds(10.75),
        );

        assert_eq!(text_input.commit_count.get(), 1);
        assert_eq!(
            text_input.cursor_rectangles.borrow().as_slice(),
            &[(10, 20, 1, 18)]
        );
    }
}
