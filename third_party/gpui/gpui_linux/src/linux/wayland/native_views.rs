use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::c_void,
    os::fd::AsFd as _,
    ptr::NonNull,
    rc::{Rc, Weak},
};

use gpui::{Bounds, Hsla, NativeViewId, PaintNativeView, Rgba, Scene, point};
use gpui_util::ResultExt as _;
use wayland_backend::client::ObjectId;
use wayland_client::{
    Connection, Proxy, QueueHandle,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_shm, wl_subcompositor, wl_subsurface, wl_surface,
    },
};
use wayland_protocols::wp::{
    single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1,
    viewporter::client::{wp_viewport, wp_viewporter},
};

use crate::linux::{HostLoop, NativeViewFrame, NativeViewNotice, WaylandClientStatePtr};

type FocusedCallback = Box<dyn FnMut(NativeViewId)>;
type KeyboardReleased = Box<dyn Fn()>;
type PageCommitted = Box<dyn Fn()>;
type PageHitTest = Box<dyn Fn(gpui::Point<gpui::Pixels>) -> bool>;
type PointerLockChanged = Box<dyn Fn(bool)>;

thread_local! {
    static OWNERS: RefCell<HashMap<usize, (Weak<WaylandNativeViews>, NativeViewId)>> =
        RefCell::default();
    static SHELLS: RefCell<HashMap<u64, WaylandShellSurfaces>> = RefCell::default();
    static HOST: RefCell<Option<Rc<dyn HostLoop>>> = RefCell::default();
    static LAST_SEQ: Cell<u64> = const { Cell::new(0) };
}

fn upcoming_seq() -> u64 {
    LAST_SEQ.get().wrapping_add(1).max(1)
}

pub(crate) fn set_attached_host(host: Option<Rc<dyn HostLoop>>) {
    if let Some(host) = &host {
        watch_host_notices(host);
    }
    HOST.with_borrow_mut(|slot| *slot = host);
}

pub(crate) fn attached_host() -> Option<Rc<dyn HostLoop>> {
    HOST.with_borrow(|slot| slot.clone())
}

pub(crate) fn settle_attached_host() {
    if let Some(host) = attached_host() {
        host.settle_native_view_notices();
    }
}

fn watch_host_notices(host: &Rc<dyn HostLoop>) {
    host.watch_native_views(Box::new(handle_notice));
}

pub(crate) fn handle_notice(notice: NativeViewNotice) {
    match notice {
        NativeViewNotice::Focused(surface) => {
            if let Some((views, id)) = owner_of(surface as usize) {
                views.notify_focused(id);
            }
        }
        NativeViewNotice::Committed(surface, seq) => {
            if let Some((views, id)) = owner_of(surface as usize) {
                views.note_committed(id, seq);
            }
        }
        NativeViewNotice::PointerLock(surface, locked) => {
            if let Some((views, id)) = owner_of(surface as usize) {
                views.set_pointer_locked(id, locked);
            }
        }
        NativeViewNotice::Gone(surface) => {
            if let Some((views, id)) = owner_of(surface as usize) {
                views.detach(id);
            }
            OWNERS.with_borrow_mut(|owners| {
                owners.remove(&(surface as usize));
            });
        }
    }
}

fn page_redrawn_after(previous: NativeViewFrame, placement: NativeViewFrame) -> bool {
    let crop = |placement: NativeViewFrame| {
        (
            placement.visible.origin.x - placement.frame.origin.x,
            placement.visible.origin.y - placement.frame.origin.y,
            placement.visible.size,
            placement.frame.size,
        )
    };
    crop(previous) != crop(placement)
}

pub(crate) fn placement_shown(shown: PlacementShown) {
    settle_attached_host();
    if let Some((views, _)) = owner_of(shown.key) {
        static NIRI: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
            std::env::var_os("NIRI_SOCKET").is_some()
                || std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktop| {
                    desktop
                        .split(':')
                        .any(|name| name.eq_ignore_ascii_case("niri"))
                })
        });
        views.placement_shown(shown, *NIRI);
    }
}

pub(super) fn owner_of(key: usize) -> Option<(Rc<WaylandNativeViews>, NativeViewId)> {
    OWNERS.with_borrow(|owners| {
        let (views, id) = owners.get(&key)?;
        Some((views.upgrade()?, *id))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaylandShellSurfaces {
    pub surface: NonNull<c_void>,
    pub xdg_surface: NonNull<c_void>,
    pub toplevel: Option<NonNull<c_void>>,
}

pub fn wayland_shell_surfaces(surface: u64) -> Option<WaylandShellSurfaces> {
    SHELLS.with_borrow(|shells| shells.get(&surface).copied())
}

pub(crate) fn remember_shell(shell: WaylandShellSurfaces) {
    SHELLS.with_borrow_mut(|shells| {
        shells.insert(shell.surface.as_ptr() as usize as u64, shell);
    });
}

pub(crate) fn forget_shell(surface: NonNull<c_void>) {
    SHELLS.with_borrow_mut(|shells| {
        shells.remove(&(surface.as_ptr() as usize as u64));
    });
}

pub(crate) fn native_view_of_surface(
    surface: &ObjectId,
) -> Option<(Rc<WaylandNativeViews>, NativeViewId)> {
    owner_of(surface.as_ptr() as usize)
}

#[derive(Clone)]
pub(crate) struct PagePointer {
    pub(crate) views: Rc<WaylandNativeViews>,
    pub(crate) id: NativeViewId,
    local: gpui::Point<gpui::Pixels>,
    buttons: u8,
}

pub fn wayland_pointer_target(surface: u64, x: f32, y: f32) -> Option<(u64, f32, f32)> {
    let (views, id) = owner_of(surface as usize)?;
    let pointer = PagePointer {
        views,
        id,
        local: point(gpui::px(x), gpui::px(y)),
        buttons: 0,
    };
    let (_, key, local) = pointer.target()?;
    Some((key, local.x.into(), local.y.into()))
}

impl PagePointer {
    pub(crate) fn target(&self) -> Option<(NativeViewId, u64, gpui::Point<gpui::Pixels>)> {
        let position = self.window_position()?;
        let views = self.views.views.try_borrow().ok()?;
        let target = |view: &AttachedView| {
            let local = if view.id == self.id {
                self.local
            } else {
                position - view.placement?.visible.origin.map(|v| gpui::px(v as f32))
            };
            Some((view.id, view.key as u64, local))
        };
        if let Some(locked) = self.views.pointer_locked.get() {
            return target(views.iter().find(|view| view.id == locked)?);
        }
        if !self.views.page_hit_test.borrow().as_ref()?(position) {
            return None;
        }
        let pixel = point(
            f32::from(position.x).floor() as i32,
            f32::from(position.y).floor() as i32,
        );
        let stack = self.views.stacked.try_borrow().ok()?;
        stack.iter().rev().find_map(|id| {
            let view = views.iter().find(|view| view.id == *id)?;
            let visible = view.placement?.visible;
            if !visible.contains(&pixel) {
                return None;
            }
            target(view)
        })
    }

    pub(crate) fn entered(surface: &ObjectId, local: gpui::Point<gpui::Pixels>) -> Option<Self> {
        let (views, id) = native_view_of_surface(surface)?;
        Some(Self {
            views,
            id,
            local,
            buttons: 0,
        })
    }

    pub(crate) fn starts_grab(&mut self, button: gpui::MouseButton, pressed: bool) -> bool {
        use gpui::{MouseButton::*, NavigationDirection::*};
        let mask = match button {
            Left => 1,
            Middle => 2,
            Right => 4,
            Navigate(Back) => 8,
            Navigate(Forward) => 16,
        };
        let first = pressed && self.buttons == 0;
        if pressed {
            self.buttons |= mask;
        } else {
            self.buttons &= !mask;
        }
        first
    }

    pub(crate) fn moved(&mut self, local: gpui::Point<gpui::Pixels>) {
        self.local = local;
    }

    pub(crate) fn window_position(&self) -> Option<gpui::Point<gpui::Pixels>> {
        self.views.window_position(self.id, self.local)
    }
}

#[cfg(test)]
pub(crate) fn logical_rect(bounds: Bounds<gpui::ScaledPixels>, scale: f32) -> Option<Bounds<i32>> {
    gpui_wgpu::native_view_logical_rect(bounds, scale)
}

pub(crate) fn native_view_frame(
    native_view: &PaintNativeView,
    scale: f32,
) -> Option<NativeViewFrame> {
    let (frame, visible) = native_view.logical_placement(scale)?;
    let device = if scale.is_finite() && scale > 0. {
        scale
    } else {
        1.
    };
    let radii = native_view
        .hole_corner_radii
        .map(|radius| (radius.0 / device * 4.).round() / 4.);
    Some(NativeViewFrame {
        frame,
        visible,
        scale,
        radii,
    })
}

fn square_where_no_page_is_beneath(pages: &[NativeViewFrame], index: usize) -> gpui::Corners<f32> {
    let placement = pages[index];
    if pages[..index]
        .iter()
        .any(|beneath| beneath.visible.intersects(&placement.visible))
    {
        placement.radii
    } else {
        gpui::Corners::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowShape {
    pub(crate) area: Bounds<i32>,
    pub(crate) square_area: Bounds<i32>,
    pub(crate) radii: gpui::Corners<f32>,
}

impl WindowShape {
    fn corners_for(&self, page: Bounds<i32>) -> gpui::Corners<f32> {
        let corner = |across: i32, down: i32, radius: f32| {
            let (across, down) = (across.max(0) as f32, down.max(0) as f32);
            let (x, y) = (radius - across, radius - down);
            if x > 0. && y > 0. && x * x + y * y > radius * radius {
                radius - across.min(down)
            } else {
                0.
            }
        };
        let left = page.left() - self.area.left();
        let top = page.top() - self.area.top();
        let right = self.area.right() - page.right();
        let bottom = self.area.bottom() - page.bottom();
        gpui::Corners {
            top_left: corner(left, top, self.radii.top_left),
            top_right: corner(right, top, self.radii.top_right),
            bottom_right: corner(right, bottom, self.radii.bottom_right),
            bottom_left: corner(left, bottom, self.radii.bottom_left),
        }
    }
}

fn larger_corners(a: gpui::Corners<f32>, b: gpui::Corners<f32>) -> gpui::Corners<f32> {
    gpui::Corners {
        top_left: a.top_left.max(b.top_left),
        top_right: a.top_right.max(b.top_right),
        bottom_right: a.bottom_right.max(b.bottom_right),
        bottom_left: a.bottom_left.max(b.bottom_left),
    }
}

pub(crate) struct BackdropGlobals {
    pub(crate) compositor: wl_compositor::WlCompositor,
    pub(crate) viewporter: wp_viewporter::WpViewporter,
    pub(crate) single_pixel_buffer: Option<WpSinglePixelBufferManagerV1>,
    pub(crate) shm: wl_shm::WlShm,
}

impl BackdropGlobals {
    fn pixel(
        &self,
        rgb: [u32; 3],
        qh: &QueueHandle<WaylandClientStatePtr>,
    ) -> Option<wl_buffer::WlBuffer> {
        let [red, green, blue] = rgb;
        if let Some(single_pixel_buffer) = &self.single_pixel_buffer {
            return Some(single_pixel_buffer.create_u32_rgba_buffer(
                red,
                green,
                blue,
                u32::MAX,
                qh,
                (),
            ));
        }
        self.shm_pixel(shm_pixel(rgb), wl_shm::Format::Xrgb8888, qh)
    }

    fn clear_pixel(&self, qh: &QueueHandle<WaylandClientStatePtr>) -> Option<wl_buffer::WlBuffer> {
        if let Some(single_pixel_buffer) = &self.single_pixel_buffer {
            return Some(single_pixel_buffer.create_u32_rgba_buffer(0, 0, 0, 0, qh, ()));
        }
        self.shm_pixel([0; 4], wl_shm::Format::Argb8888, qh)
    }

    fn shm_pixel(
        &self,
        pixel: [u8; 4],
        format: wl_shm::Format,
        qh: &QueueHandle<WaylandClientStatePtr>,
    ) -> Option<wl_buffer::WlBuffer> {
        let fd = shm_file(&pixel).log_err()?;
        let pool = self.shm.create_pool(fd.as_fd(), pixel.len() as i32, qh, ());
        let buffer = pool.create_buffer(0, 1, 1, 4, format, qh, ());
        pool.destroy();
        Some(buffer)
    }
}

fn shm_pixel([red, green, blue]: [u32; 3]) -> [u8; 4] {
    let byte = |channel: u32| (channel >> 24) as u8;
    [byte(blue), byte(green), byte(red), u8::MAX]
}

fn shm_file(contents: &[u8]) -> anyhow::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd as _;
    let name = c"gpui-native-view-backdrop";
    let raw = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    if raw < 0 {
        anyhow::bail!("memfd_create failed: {}", std::io::Error::last_os_error());
    }
    let fd = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) };
    let mut file = std::fs::File::from(fd);
    std::io::Write::write_all(&mut file, contents)?;
    Ok(file.into())
}

struct Backdrop {
    surface: wl_surface::WlSurface,
    subsurface: wl_subsurface::WlSubsurface,
    viewport: wp_viewport::WpViewport,
    buffer: Option<(wl_buffer::WlBuffer, [u32; 3])>,
    area: Option<Bounds<i32>>,
}

impl Backdrop {
    fn destroy(self) {
        self.subsurface.destroy();
        self.viewport.destroy();
        self.surface.destroy();
        if let Some((buffer, _)) = self.buffer {
            buffer.destroy();
        }
    }
}

struct InputStop {
    surface: wl_surface::WlSurface,
    subsurface: wl_subsurface::WlSubsurface,
    buffer: wl_buffer::WlBuffer,
    mapped: bool,
}

impl InputStop {
    fn destroy(self) {
        self.subsurface.destroy();
        self.surface.destroy();
        self.buffer.destroy();
    }
}

pub(crate) fn backdrop_rgb(background: Hsla) -> [u32; 3] {
    let color = if background.a > 0.0 {
        Rgba::from(background)
    } else {
        Rgba::from(gpui::white())
    };
    let channel =
        |value: f32| (f64::from(value.clamp(0.0, 1.0)) * f64::from(u32::MAX)).round() as u32;
    [channel(color.r), channel(color.g), channel(color.b)]
}

const SPARE: i32 = 4;

fn grown_to_whole_pixels(length: i32, scale: f32) -> i32 {
    if !scale.is_finite() || scale <= 0. {
        return length;
    }
    let steps = (f64::from(scale) * 120.).round() as i64;
    (0..=SPARE)
        .map(|spare| length.saturating_add(spare))
        .find(|length| i64::from(*length).saturating_mul(steps) % 120 == 0)
        .unwrap_or(length)
}

fn on_whole_pixels(
    pages: &[NativeViewFrame],
    index: usize,
    window: Option<Bounds<i32>>,
    resizing: bool,
) -> NativeViewFrame {
    let placement = pages[index];
    let (frame, visible) = (placement.frame, placement.visible);
    let on_another_page = pages[..index]
        .iter()
        .any(|beneath| beneath.visible.intersects(&visible));
    let Some(window) = window.filter(|_| !on_another_page) else {
        return placement;
    };
    let grown = |area: Bounds<i32>, left: i32, top: i32, right: i32, bottom: i32| {
        Bounds::from_corners(
            point(area.left() - left, area.top() - top),
            point(area.right() + right, area.bottom() + bottom),
        )
    };
    let under_the_window = |left, top, right, bottom| {
        let shown = grown(visible, left, top, right, bottom);
        shown.intersect(&window) == shown
            && !pages.iter().enumerate().any(|(other, page)| {
                other != index
                    && page.visible.intersects(&shown)
                    && !page.visible.intersects(&visible)
            })
    };
    let wider = grown_to_whole_pixels(frame.size.width, placement.scale) - frame.size.width;
    let (left, right) = if under_the_window(0, 0, wider, 0) {
        (0, wider)
    } else if !resizing && under_the_window(wider, 0, 0, 0) {
        (wider, 0)
    } else {
        (0, 0)
    };
    let taller = grown_to_whole_pixels(frame.size.height, placement.scale) - frame.size.height;
    let (top, bottom) = if under_the_window(0, 0, 0, taller) {
        (0, taller)
    } else if !resizing && under_the_window(0, taller, 0, 0) {
        (taller, 0)
    } else {
        (0, 0)
    };
    let uncut = |shown: i32, whole: i32, spare: i32| if shown == whole { spare } else { 0 };
    NativeViewFrame {
        frame: grown(frame, left, top, right, bottom),
        visible: grown(
            visible,
            uncut(visible.left(), frame.left(), left),
            uncut(visible.top(), frame.top(), top),
            uncut(visible.right(), frame.right(), right),
            uncut(visible.bottom(), frame.bottom(), bottom),
        ),
        ..placement
    }
}

fn crop_where_uncovered(
    pages: &[NativeViewFrame],
    index: usize,
    window: Option<Bounds<i32>>,
) -> NativeViewFrame {
    let placement = pages[index];
    let beside_another_page = pages
        .iter()
        .enumerate()
        .any(|(other, page)| other != index && page.visible.intersects(&placement.frame));
    let Some(window) = window else {
        return placement;
    };
    let inside_window = placement.frame.intersect(&window);
    if beside_another_page || inside_window.size.width <= 0 || inside_window.size.height <= 0 {
        return placement;
    }
    NativeViewFrame {
        visible: inside_window,
        ..placement
    }
}

fn backdrop_area(visible: impl Iterator<Item = Bounds<i32>>) -> Option<Bounds<i32>> {
    visible.reduce(|area, visible| area.union(&visible))
}

struct AttachedView {
    id: NativeViewId,
    generation: u64,
    key: usize,
    unplaced: bool,
    attach_reported: bool,
    subsurface: Option<wl_subsurface::WlSubsurface>,
    surface: wl_surface::WlSurface,
    placement: Option<NativeViewFrame>,
    placements_sent: u64,
    sent: Option<NativeViewFrame>,
    placement_unshown: Option<(u64, PendingPageFrame)>,
    niri_watch: Option<NiriPageWatch>,
    resize: ResizeWait,
    positioned_by_next_parent_commit: bool,
}

pub(crate) const RESIZE_WAIT_CAP: std::time::Duration = std::time::Duration::from_millis(100);
pub(crate) const NEXT_RESIZE_WAIT_CAP: std::time::Duration = std::time::Duration::from_millis(50);

pub(crate) type PlacedPages = Vec<(NativeViewId, NativeViewFrame, Hsla)>;

fn unseen_pages_beneath_the_others(placed: PlacedPages, unseen: &[NativeViewId]) -> PlacedPages {
    let (mut pages, seen): (PlacedPages, PlacedPages) = placed
        .into_iter()
        .partition(|(id, _, _)| unseen.contains(id));
    if let Some((_, _, backdrop)) = seen.first() {
        for (_, _, background) in &mut pages {
            *background = *backdrop;
        }
    }
    pages.extend(seen);
    pages
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ResizeWait {
    held: Option<HeldSize>,
    committed: u64,
    unresponsive: bool,
    synced: bool,
    live_until: Option<std::time::Instant>,
    live_target: Option<PageShape>,
    kept_up_at: Option<std::time::Instant>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldSize {
    seq: u64,
    size: PageShape,
    until: std::time::Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PageShape {
    size: gpui::Size<i32>,
    crop: Bounds<i32>,
}

impl PageShape {
    fn of(placement: NativeViewFrame) -> Self {
        Self {
            size: placement.frame.size,
            crop: Bounds {
                origin: point(
                    placement.visible.origin.x - placement.frame.origin.x,
                    placement.visible.origin.y - placement.frame.origin.y,
                ),
                size: placement.visible.size,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResizeStep {
    Present,
    Place(u64, std::time::Instant),
    Wait(std::time::Instant),
    GaveUp,
}

impl ResizeWait {
    pub(crate) fn step(
        &mut self,
        shown: Option<PageShape>,
        target: PageShape,
        next_seq: u64,
        now: std::time::Instant,
    ) -> ResizeStep {
        if shown.is_none_or(|shown| shown == target) {
            self.held = None;
            return ResizeStep::Present;
        }
        if self.live_until.is_some_and(|until| now < until) {
            self.held = None;
            if self.live_target != Some(target) {
                self.live_target = Some(target);
                self.live_until = Some(now + RESIZE_WAIT_CAP);
            }
            return ResizeStep::Present;
        }
        if self.unresponsive {
            self.held = None;
            return ResizeStep::Present;
        }
        match self.held {
            Some(held) if held.size == target => {
                if self.committed >= held.seq {
                    self.kept_up_at = Some(now);
                    ResizeStep::Present
                } else if now >= held.until {
                    self.unresponsive = true;
                    self.held = None;
                    self.live_target = Some(target);
                    self.live_until = Some(now + RESIZE_WAIT_CAP);
                    ResizeStep::GaveUp
                } else {
                    ResizeStep::Wait(held.until)
                }
            }
            Some(_) => {
                self.held = None;
                self.live_target = Some(target);
                self.live_until = Some(now + RESIZE_WAIT_CAP);
                ResizeStep::Present
            }
            None => {
                let still_moving = self
                    .kept_up_at
                    .is_some_and(|at| now.saturating_duration_since(at) < RESIZE_WAIT_CAP);
                let until = now
                    + if still_moving {
                        NEXT_RESIZE_WAIT_CAP
                    } else {
                        RESIZE_WAIT_CAP
                    };
                self.held = Some(HeldSize {
                    seq: next_seq,
                    size: target,
                    until,
                });
                ResizeStep::Place(next_seq, until)
            }
        }
    }

    pub(crate) fn committed(&mut self, seq: u64) -> bool {
        self.committed = self.committed.max(seq);
        self.unresponsive = false;
        let releases_hold = self.held.is_some_and(|held| seq >= held.seq) && !self.synced;
        self.synced |= releases_hold;
        releases_hold
    }

    fn has_committed(&self, seq: u64) -> bool {
        self.committed >= seq
    }

    fn presented(&mut self) -> bool {
        self.held = None;
        std::mem::take(&mut self.synced)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlacementShown {
    key: usize,
    generation: u64,
    placement: u64,
}

struct PendingPageFrame(wl_callback::WlCallback);

impl Drop for PendingPageFrame {
    fn drop(&mut self) {
        if let Some(backend) = self.0.backend().upgrade() {
            let _ = backend.destroy_object(&self.0.id());
        }
    }
}

struct NiriPageWatch {
    placement: u64,
    pending: Option<PendingPageFrame>,
    timer: Weak<()>,
}

pub(crate) struct WaylandNativeViews {
    connection: Connection,
    parent: wl_surface::WlSurface,
    subcompositor: Option<wl_subcompositor::WlSubcompositor>,
    qh: QueueHandle<WaylandClientStatePtr>,
    host: Option<Rc<dyn HostLoop>>,
    backdrop_globals: Option<BackdropGlobals>,
    backdrop: RefCell<Option<Backdrop>>,
    input_stop: RefCell<Option<InputStop>>,
    views: RefCell<Vec<AttachedView>>,
    stacked: RefCell<Vec<NativeViewId>>,
    page_hit_test: RefCell<Option<PageHitTest>>,
    pointer_locked: Cell<Option<NativeViewId>>,
    pointer_lock_changed: RefCell<Option<PointerLockChanged>>,
    focused: Cell<Option<NativeViewId>>,
    focused_callback: Cell<Option<FocusedCallback>>,
    scale: Cell<f32>,
    window_area: Cell<Option<Bounds<i32>>>,
    window_shape: Cell<Option<WindowShape>>,
    synchronized: Cell<bool>,
    parent_geometry_pending: Cell<bool>,
    generations: Cell<u64>,
    keyboard_released: RefCell<Option<KeyboardReleased>>,
    page_committed: RefCell<Option<PageCommitted>>,
    resize_waits_gave_up: Cell<u32>,
}

struct WaylandNativeViewAttachment {
    views: Weak<WaylandNativeViews>,
    id: NativeViewId,
    generation: u64,
}

impl Drop for WaylandNativeViewAttachment {
    fn drop(&mut self) {
        if let Some(views) = self.views.upgrade() {
            views.detach_generation(self.id, Some(self.generation));
        }
    }
}

impl WaylandNativeViews {
    pub(crate) fn new(
        connection: Connection,
        parent: wl_surface::WlSurface,
        subcompositor: Option<wl_subcompositor::WlSubcompositor>,
        qh: QueueHandle<WaylandClientStatePtr>,
        host: Option<Rc<dyn HostLoop>>,
        backdrop_globals: Option<BackdropGlobals>,
    ) -> Rc<Self> {
        Rc::new(Self {
            connection,
            parent,
            subcompositor,
            qh,
            host,
            backdrop_globals,
            backdrop: RefCell::default(),
            input_stop: RefCell::default(),
            views: RefCell::default(),
            stacked: RefCell::default(),
            page_hit_test: RefCell::default(),
            pointer_locked: Cell::new(None),
            pointer_lock_changed: RefCell::new(None),
            focused: Cell::new(None),
            focused_callback: Cell::new(None),
            scale: Cell::new(1.0),
            window_area: Cell::new(None),
            window_shape: Cell::new(None),
            synchronized: Cell::new(false),
            parent_geometry_pending: Cell::new(false),
            generations: Cell::new(0),
            keyboard_released: RefCell::new(None),
            page_committed: RefCell::new(None),
            resize_waits_gave_up: Cell::new(0),
        })
    }

    fn window_handle(&self) -> u64 {
        self.parent.id().as_ptr() as usize as u64
    }

    pub(crate) fn set_scale(&self, scale: f32) {
        if scale.is_finite() && scale > 0.0 {
            self.scale.set(scale);
        }
    }

    pub(crate) fn set_window_area(&self, area: Bounds<i32>) {
        self.window_area
            .set((area.size.width > 0 && area.size.height > 0).then_some(area));
    }

    pub(crate) fn rounds_page_corners(&self) -> bool {
        self.host
            .as_ref()
            .is_some_and(|host| host.rounds_page_corners())
    }

    pub(crate) fn set_window_shape(&self, shape: Option<WindowShape>) {
        self.window_shape.set(shape);
    }

    fn settle_notices(&self) {
        if let Some(host) = &self.host {
            host.settle_native_view_notices();
        }
    }

    pub(crate) fn page_placements(&self, scene: &Scene) -> PlacedPages {
        self.settle_notices();
        let scale = self.scale.get();
        let mut placed = PlacedPages::new();
        let mut unseen = Vec::new();
        {
            let Ok(views) = self.views.try_borrow() else {
                return placed;
            };
            for native_view in scene.attached_native_views() {
                if placed.iter().any(|(id, _, _)| *id == native_view.id)
                    || !views.iter().any(|attached| attached.id == native_view.id)
                {
                    continue;
                }
                if let Some(placement) = native_view_frame(native_view, scale) {
                    placed.push((native_view.id, placement, native_view.background));
                    if native_view.opacity <= 0. {
                        unseen.push(native_view.id);
                    }
                }
            }
        }
        let pages: Vec<NativeViewFrame> =
            placed.iter().map(|(_, placement, _)| *placement).collect();
        let window = self.window_area.get();
        let resizing = self.synchronized.get();
        let pages: Vec<NativeViewFrame> = (0..pages.len())
            .map(|index| on_whole_pixels(&pages, index, window, resizing))
            .collect();
        for (index, (_, placement, _)) in placed.iter_mut().enumerate() {
            let cropped = crop_where_uncovered(&pages, index, window);
            let own = square_where_no_page_is_beneath(&pages, index);
            let radii = self.window_shape.get().map_or(own, |shape| {
                larger_corners(own, shape.corners_for(cropped.visible))
            });
            *placement = NativeViewFrame { radii, ..cropped };
        }
        unseen_pages_beneath_the_others(placed, &unseen)
    }

    pub(crate) fn set_page_committed(&self, committed: PageCommitted) {
        *self.page_committed.borrow_mut() = Some(committed);
    }

    pub(super) fn set_page_hit_test(&self, test: PageHitTest) {
        *self.page_hit_test.borrow_mut() = Some(test);
    }

    pub(crate) fn set_pointer_lock_changed(&self, changed: PointerLockChanged) {
        *self.pointer_lock_changed.borrow_mut() = Some(changed);
    }

    pub(crate) fn is_pointer_locked(&self) -> bool {
        self.pointer_locked.get().is_some()
    }

    fn apply_stacking(&self, shown_order: &[NativeViewId]) {
        let locked = self.pointer_locked.get();
        if let Some(backdrop) = self.backdrop.borrow().as_ref() {
            backdrop.subsurface.place_below(&self.parent);
        }
        for id in shown_order.iter() {
            if let Some(subsurface) = self
                .views
                .borrow()
                .iter()
                .find(|attached| attached.id == *id)
                .and_then(|attached| attached.subsurface.clone())
            {
                if locked == Some(*id) {
                    subsurface.place_above(&self.parent);
                } else {
                    subsurface.place_below(&self.parent);
                }
            }
        }
        if let Some(input_stop) = self.input_stop.borrow().as_ref() {
            input_stop.subsurface.place_below(&self.parent);
        }
        *self.stacked.borrow_mut() = shown_order.to_vec();
    }

    pub(crate) fn set_pointer_locked(&self, id: NativeViewId, locked: bool) {
        if (self.pointer_locked.get() == Some(id)) == locked {
            return;
        }
        self.pointer_locked.set(locked.then_some(id));
        let order = self.stacked.borrow().clone();
        self.apply_stacking(&order);
        if let Ok(changed) = self.pointer_lock_changed.try_borrow()
            && let Some(changed) = changed.as_ref()
        {
            changed(locked);
        }
        if !self.a_resized_page_waits_for_the_window() {
            self.parent.commit();
        }
        self.connection.flush().log_err();
    }

    fn a_resized_page_waits_for_the_window(&self) -> bool {
        self.views
            .borrow()
            .iter()
            .any(|attached| attached.resize.synced)
    }

    fn next_seq(&self) -> u64 {
        let seq = upcoming_seq();
        LAST_SEQ.set(seq);
        seq
    }

    pub(crate) fn set_keyboard_released(&self, released: KeyboardReleased) {
        *self.keyboard_released.borrow_mut() = Some(released);
    }

    pub(crate) fn set_focused_callback(&self, callback: FocusedCallback) {
        self.focused_callback.set(Some(callback));
    }

    pub(crate) fn has_keyboard(&self) -> bool {
        self.focused.get().is_some()
    }

    pub(crate) fn focused(&self) -> Option<NativeViewId> {
        self.focused.get()
    }

    pub(crate) fn host(&self) -> Option<&Rc<dyn HostLoop>> {
        self.host.as_ref()
    }

    pub(crate) fn attach(
        self: &Rc<Self>,
        id: NativeViewId,
        view: NonNull<c_void>,
    ) -> Option<Box<dyn Any>> {
        self.subcompositor.as_ref()?;
        let key = view.as_ptr() as usize;
        if self.parent.id().as_ptr() as usize == key {
            log::error!("a GPUI window can't host its own surface");
            return None;
        }
        if let Some((owner, previous_id)) = owner_of(key) {
            owner.detach(previous_id);
        }
        self.detach(id);
        let surface_id =
            unsafe { ObjectId::from_ptr(wl_surface::WlSurface::interface(), view.as_ptr().cast()) }
                .map_err(|_| anyhow::anyhow!("a native view on Wayland must be a wl_surface"))
                .log_err()?;
        let surface = wl_surface::WlSurface::from_id(&self.connection, surface_id)
            .map_err(|error| anyhow::anyhow!("{error:?}"))
            .log_err()?;
        let generation = self.generations.get().wrapping_add(1);
        self.generations.set(generation);
        self.views.borrow_mut().push(AttachedView {
            id,
            generation,
            key,
            unplaced: true,
            attach_reported: false,
            subsurface: None,
            surface,
            placement: None,
            placements_sent: 0,
            sent: None,
            placement_unshown: None,
            niri_watch: None,
            resize: ResizeWait::default(),
            positioned_by_next_parent_commit: false,
        });
        OWNERS.with_borrow_mut(|owners| {
            owners.insert(key, (Rc::downgrade(self), id));
        });
        Some(Box::new(WaylandNativeViewAttachment {
            views: Rc::downgrade(self),
            id,
            generation,
        }))
    }

    fn page_subsurface(
        &self,
        surface: &wl_surface::WlSurface,
    ) -> Option<wl_subsurface::WlSubsurface> {
        let subsurface =
            self.subcompositor
                .as_ref()?
                .get_subsurface(surface, &self.parent, &self.qh, ());
        subsurface.set_sync();
        Some(subsurface)
    }

    pub(crate) fn detach(&self, id: NativeViewId) {
        self.detach_generation(id, None);
    }

    fn detach_generation(&self, id: NativeViewId, generation: Option<u64>) {
        let removed = {
            let Ok(mut views) = self.views.try_borrow_mut() else {
                log::error!("a native view detached while its window was placing views");
                return;
            };
            let Some(index) = views.iter().position(|attached| {
                attached.id == id
                    && generation.is_none_or(|generation| attached.generation == generation)
            }) else {
                return;
            };
            views.remove(index)
        };
        if let Ok(mut stacked) = self.stacked.try_borrow_mut() {
            stacked.retain(|stacked| *stacked != id);
        }
        self.set_pointer_locked(id, false);
        if self.focused.get() == Some(id) {
            self.set_focused(None);
            if let Ok(released) = self.keyboard_released.try_borrow()
                && let Some(released) = released.as_ref()
            {
                released();
            }
        }
        OWNERS.with_borrow_mut(|owners| {
            if owners
                .get(&removed.key)
                .is_some_and(|(owner, owned)| *owned == id && owner.as_ptr() == self as *const _)
            {
                owners.remove(&removed.key);
            }
        });
        if let Some(subsurface) = removed.subsurface {
            subsurface.destroy();
        }
        if removed.resize.held.is_some() {
            self.report_page_committed();
        }
        if removed.attach_reported
            && let Some(host) = &self.host
        {
            host.native_view_attached(
                self.window_handle(),
                removed.key as u64,
                removed.generation,
                false,
            );
        }
        self.connection.flush().log_err();
    }

    pub(crate) fn detach_all(&self) {
        let ids: Vec<_> = self.views.borrow().iter().map(|view| view.id).collect();
        for id in ids {
            self.detach(id);
        }
        if let Some(backdrop) = self.backdrop.borrow_mut().take() {
            backdrop.destroy();
        }
        if let Some(input_stop) = self.input_stop.borrow_mut().take() {
            input_stop.destroy();
        }
    }

    pub(crate) fn has_views(&self) -> bool {
        !self.views.borrow().is_empty()
    }

    pub(crate) fn set_synchronized(&self, synchronized: bool) {
        if self.synchronized.replace(synchronized) == synchronized {
            return;
        }
        for attached in self.views.borrow().iter() {
            if let Some(subsurface) = &attached.subsurface {
                if synchronized {
                    subsurface.set_sync();
                } else {
                    subsurface.set_desync();
                }
            }
        }
    }

    pub(crate) fn note_committed(&self, id: NativeViewId, seq: u64) {
        let released = {
            let Ok(mut views) = self.views.try_borrow_mut() else {
                log::error!("a page committed while its window was placing views");
                return;
            };
            let Some(attached) = views.iter_mut().find(|attached| attached.id == id) else {
                return;
            };
            let released = attached.resize.committed(seq);
            if released && let Some(subsurface) = &attached.subsurface {
                subsurface.set_sync();
            }
            released
        };
        if released {
            self.report_page_committed();
        }
    }

    fn report_page_committed(&self) {
        if let Ok(committed) = self.page_committed.try_borrow()
            && let Some(committed) = committed.as_ref()
        {
            committed();
        }
    }

    pub(crate) fn take_resize_waits_gave_up(&self) -> u32 {
        self.resize_waits_gave_up.replace(0)
    }

    pub(crate) fn hold_pages(
        &self,
        placements: &[(NativeViewId, NativeViewFrame, Hsla)],
        now: std::time::Instant,
    ) -> Option<std::time::Instant> {
        self.settle_notices();
        let mut deadline: Option<std::time::Instant> = None;
        let mut to_place = Vec::new();
        {
            let Ok(mut views) = self.views.try_borrow_mut() else {
                return None;
            };
            for (id, placement, _) in placements.iter().copied() {
                let Some(attached) = views.iter_mut().find(|attached| attached.id == id) else {
                    continue;
                };
                let shown = attached.placement.map(PageShape::of);
                match attached
                    .resize
                    .step(shown, PageShape::of(placement), upcoming_seq(), now)
                {
                    ResizeStep::Present => {}
                    ResizeStep::GaveUp => {
                        self.resize_waits_gave_up
                            .set(self.resize_waits_gave_up.get().saturating_add(1));
                    }
                    ResizeStep::Wait(until) => {
                        deadline = Some(deadline.map_or(until, |earliest| earliest.min(until)));
                    }
                    ResizeStep::Place(seq, until) => {
                        LAST_SEQ.set(seq);
                        attached.placements_sent = seq;
                        attached.sent = Some(placement);
                        to_place.push((attached.key as u64, placement, seq));
                        deadline = Some(deadline.map_or(until, |earliest| earliest.min(until)));
                    }
                }
            }
        }
        if let Some(host) = &self.host {
            let window = self.window_handle();
            for (view, placement, seq) in to_place {
                host.place_native_view(window, view, placement, seq, false);
            }
        }
        deadline
    }

    pub(crate) fn hosts_every(&self, pages: &PlacedPages) -> bool {
        self.settle_notices();
        self.views.try_borrow().is_ok_and(|views| {
            pages
                .iter()
                .all(|(id, _, _)| views.iter().any(|attached| attached.id == *id))
        })
    }

    pub(crate) fn shown(&self, scene: &Scene) -> Vec<NativeViewId> {
        let scale = self.scale.get();
        let Ok(views) = self.views.try_borrow() else {
            return Vec::new();
        };
        let mut shown: Vec<NativeViewId> = Vec::new();
        for native_view in scene.attached_native_views() {
            if shown.contains(&native_view.id)
                || !views.iter().any(|attached| attached.id == native_view.id)
            {
                continue;
            }
            if native_view_frame(native_view, scale).is_some() {
                shown.push(native_view.id);
            }
        }
        shown
    }

    pub(crate) fn place_pages(&self, placed: PlacedPages) -> Vec<NativeViewId> {
        if self.views.borrow().is_empty() {
            self.place_backdrop(None, Hsla::default());
            self.place_input_stop(false);
            return Vec::new();
        }
        self.settle_notices();
        let background = placed.first().map(|(_, _, background)| *background);
        let shown_order: Vec<NativeViewId> = placed.iter().map(|(id, _, _)| *id).collect();
        let placements: Vec<(NativeViewId, NativeViewFrame)> = placed
            .into_iter()
            .map(|(id, placement, _)| (id, placement))
            .collect();
        let arriving = self.size_arriving_pages(&placements);
        let mapped = self.map_arriving_pages(&placements);
        let mut to_report = Vec::new();
        for attached in self.views.borrow_mut().iter_mut() {
            let placement = placements
                .iter()
                .find(|(id, _)| *id == attached.id)
                .map(|(_, placement)| *placement);
            attached.unplaced = false;
            let moved = attached.placement != placement;
            let unsent = placement.is_some() && attached.sent != placement;
            if !moved && !unsent {
                continue;
            }
            let redrawn = moved
                && placement.is_some_and(|placement| {
                    attached
                        .placement
                        .is_none_or(|previous| page_redrawn_after(previous, placement))
                });
            if moved {
                attached.placement = placement;
                match (placement, &attached.subsurface) {
                    (Some(placement), Some(subsurface)) if !mapped.contains(&attached.id) => {
                        subsurface
                            .set_position(placement.visible.origin.x, placement.visible.origin.y)
                    }
                    (None, Some(subsurface)) => {
                        subsurface.destroy();
                        attached.subsurface = None;
                    }
                    _ => {}
                }
            }
            let Some(placement) = placement else {
                attached.sent = None;
                attached.placement_unshown = None;
                attached.niri_watch = None;
                continue;
            };
            if unsent {
                attached.placements_sent = self.next_seq();
                attached.sent = Some(placement);
            }
            let shown_now = unsent || !attached.resize.has_committed(attached.placements_sent);
            if shown_now
                && !self.synchronized.get()
                && let Some(subsurface) = &attached.subsurface
            {
                subsurface.set_sync();
                attached.positioned_by_next_parent_commit = true;
            }
            to_report.push((
                attached.key,
                attached.generation,
                attached.placements_sent,
                redrawn.then(|| attached.surface.clone()),
                placement,
                shown_now && !arriving.contains(&attached.id),
            ));
        }
        if let Some(host) = &self.host {
            let window = self.window_handle();
            for (key, generation, sent, surface, placement, untold) in to_report {
                if untold {
                    host.place_native_view(window, key as u64, placement, sent, true);
                }
                let Some(surface) = surface else {
                    continue;
                };
                let shown = PendingPageFrame(surface.frame(
                    &self.qh,
                    PlacementShown {
                        key,
                        generation,
                        placement: sent,
                    },
                ));
                if let Some(attached) = self
                    .views
                    .borrow_mut()
                    .iter_mut()
                    .find(|attached| attached.key == key && attached.generation == generation)
                {
                    attached.placement_unshown = Some((sent, shown));
                    attached.niri_watch = None;
                }
            }
        }
        let area = backdrop_area(placements.iter().map(|(_, placement)| placement.visible));
        let area = match self.window_shape.get() {
            Some(shape) => area
                .map(|area| area.intersect(&shape.square_area))
                .filter(|area| area.size.width > 0 && area.size.height > 0),
            None => area,
        };
        let backdrop_created = self.place_backdrop(area, background.unwrap_or_default());
        let input_stop_created = self.place_input_stop(area.is_some());
        if backdrop_created
            || input_stop_created
            || !mapped.is_empty()
            || *self.stacked.borrow() != shown_order
        {
            self.apply_stacking(&shown_order);
        }
        shown_order
    }

    fn size_arriving_pages(
        &self,
        placements: &[(NativeViewId, NativeViewFrame)],
    ) -> Vec<NativeViewId> {
        let (Some(host), Some(_)) = (&self.host, &self.subcompositor) else {
            return Vec::new();
        };
        let mut arriving = Vec::new();
        for attached in self.views.borrow_mut().iter_mut() {
            if attached.subsurface.is_none()
                && let Some((id, placement)) = placements.iter().find(|(id, _)| *id == attached.id)
            {
                attached.placements_sent = self.next_seq();
                attached.sent = Some(*placement);
                arriving.push((
                    *id,
                    attached.key as u64,
                    *placement,
                    attached.placements_sent,
                ));
            }
        }
        let window = self.window_handle();
        arriving
            .into_iter()
            .map(|(id, view, placement, seq)| {
                host.place_native_view(window, view, placement, seq, true);
                id
            })
            .collect()
    }

    fn map_arriving_pages(
        &self,
        placements: &[(NativeViewId, NativeViewFrame)],
    ) -> Vec<NativeViewId> {
        let mut mapped = Vec::new();
        let resize_waits_for_window_buffer =
            self.synchronized.get() || self.a_resized_page_waits_for_the_window();
        let input_stop = self.input_stop.borrow();
        let above = input_stop
            .as_ref()
            .map_or(&self.parent, |input_stop| &input_stop.surface);
        for attached in self.views.borrow_mut().iter_mut() {
            let Some((_, placement)) = placements.iter().find(|(id, _)| *id == attached.id) else {
                continue;
            };
            if attached.subsurface.is_some() {
                continue;
            }
            let Some(subsurface) = self.page_subsurface(&attached.surface) else {
                continue;
            };
            subsurface.set_position(placement.visible.origin.x, placement.visible.origin.y);
            subsurface.place_below(above);
            attached.subsurface = Some(subsurface);
            attached.positioned_by_next_parent_commit = true;
            mapped.push(attached.id);
        }
        if !mapped.is_empty() && !resize_waits_for_window_buffer {
            self.parent.commit();
        }
        mapped
    }

    fn place_input_stop(&self, pages_shown: bool) -> bool {
        let (Some(globals), Some(subcompositor)) = (&self.backdrop_globals, &self.subcompositor)
        else {
            return false;
        };
        let mut input_stop = self.input_stop.borrow_mut();
        let created = input_stop.is_none() && pages_shown;
        if created {
            let Some(buffer) = globals.clear_pixel(&self.qh) else {
                return false;
            };
            let surface = globals.compositor.create_surface(&self.qh, ());
            let subsurface = subcompositor.get_subsurface(&surface, &self.parent, &self.qh, ());
            subsurface.set_sync();
            let no_input = globals.compositor.create_region(&self.qh, ());
            surface.set_input_region(Some(&no_input));
            no_input.destroy();
            *input_stop = Some(InputStop {
                surface,
                subsurface,
                buffer,
                mapped: false,
            });
        }
        let Some(input_stop) = input_stop.as_mut() else {
            return false;
        };
        if input_stop.mapped != pages_shown {
            input_stop
                .surface
                .attach(pages_shown.then_some(&input_stop.buffer), 0, 0);
            if pages_shown {
                input_stop.surface.damage(0, 0, 1, 1);
            }
            input_stop.surface.commit();
            input_stop.mapped = pages_shown;
        }
        created
    }

    fn place_backdrop(&self, area: Option<Bounds<i32>>, background: Hsla) -> bool {
        let (Some(globals), Some(subcompositor)) = (&self.backdrop_globals, &self.subcompositor)
        else {
            return false;
        };
        let mut backdrop = self.backdrop.borrow_mut();
        let created = backdrop.is_none() && area.is_some();
        if created {
            let surface = globals.compositor.create_surface(&self.qh, ());
            let subsurface = subcompositor.get_subsurface(&surface, &self.parent, &self.qh, ());
            subsurface.set_sync();
            let viewport = globals.viewporter.get_viewport(&surface, &self.qh, ());
            let no_input = globals.compositor.create_region(&self.qh, ());
            surface.set_input_region(Some(&no_input));
            no_input.destroy();
            *backdrop = Some(Backdrop {
                surface,
                subsurface,
                viewport,
                buffer: None,
                area: None,
            });
        }
        let Some(backdrop) = backdrop.as_mut() else {
            return false;
        };
        let rgb = backdrop_rgb(background);
        let repaint = backdrop.buffer.as_ref().map(|(_, painted)| *painted) != Some(rgb);
        if backdrop.area == area && (area.is_none() || !repaint) {
            return created;
        }
        let Some(area) = area else {
            backdrop.surface.attach(None, 0, 0);
            backdrop.surface.commit();
            backdrop.area = None;
            return created;
        };
        if repaint {
            let Some(buffer) = globals.pixel(rgb, &self.qh) else {
                return created;
            };
            backdrop.surface.attach(Some(&buffer), 0, 0);
            if let Some((previous, _)) = backdrop.buffer.replace((buffer, rgb)) {
                previous.destroy();
            }
        } else if let Some((buffer, _)) = &backdrop.buffer {
            backdrop.surface.attach(Some(buffer), 0, 0);
        }
        let (width, height) = (area.size.width, area.size.height);
        backdrop.viewport.set_destination(width, height);
        let opaque = globals.compositor.create_region(&self.qh, ());
        opaque.add(0, 0, width, height);
        backdrop.surface.set_opaque_region(Some(&opaque));
        opaque.destroy();
        backdrop.surface.damage(0, 0, width, height);
        backdrop.surface.commit();
        backdrop
            .subsurface
            .set_position(area.origin.x, area.origin.y);
        backdrop.area = Some(area);
        created
    }

    pub(crate) fn frame_shown(&self, id: NativeViewId) -> Option<bool> {
        self.host.as_ref()?;
        self.views
            .borrow()
            .iter()
            .find(|view| view.id == id)
            .map(|view| view.subsurface.is_some() && view.placement_unshown.is_none())
    }

    pub(crate) fn placements_shown(&self) -> bool {
        let Ok(views) = self.views.try_borrow() else {
            return true;
        };
        views
            .iter()
            .all(|attached| attached.placement_unshown.is_none())
    }

    fn placement_shown(self: &Rc<Self>, shown: PlacementShown, niri: bool) {
        let Ok(mut views) = self.views.try_borrow_mut() else {
            return;
        };
        let Some(view) = views
            .iter_mut()
            .find(|view| view.key == shown.key && view.generation == shown.generation)
        else {
            return;
        };
        if view
            .placement_unshown
            .as_ref()
            .is_some_and(|(sent, _)| *sent == shown.placement)
        {
            view.placement_unshown = None;
            if niri {
                view.niri_watch = Some(NiriPageWatch {
                    placement: shown.placement,
                    pending: None,
                    timer: Weak::new(),
                });
            }
        }
        if let Some(watch) = &mut view.niri_watch
            && watch.placement == shown.placement
        {
            watch.pending = None;
            if watch.timer.strong_count() == 0 {
                self.watch_page(&view.surface, shown, watch);
            }
        }
    }

    fn watch_page(
        self: &Rc<Self>,
        surface: &wl_surface::WlSurface,
        shown: PlacementShown,
        watch: &mut NiriPageWatch,
    ) {
        let Some(host) = &self.host else { return };
        watch.pending = Some(PendingPageFrame(surface.frame(&self.qh, shown)));
        let timer = Rc::new(());
        watch.timer = Rc::downgrade(&timer);
        let window = Rc::downgrade(self);
        host.post_task(
            std::time::Duration::from_millis(50),
            Box::new(move || {
                if let Some(window) = window.upgrade() {
                    window.check_page(shown, &timer);
                }
            }),
        );
    }

    fn check_page(self: &Rc<Self>, shown: PlacementShown, timer: &Rc<()>) {
        self.settle_notices();
        let mut views = self.views.borrow_mut();
        let Some(view) = views
            .iter_mut()
            .find(|view| view.key == shown.key && view.generation == shown.generation)
        else {
            return;
        };
        let Some(watch) = &mut view.niri_watch else {
            return;
        };
        if !watch.timer.ptr_eq(&Rc::downgrade(timer)) {
            return;
        }
        if watch.pending.is_none() {
            self.watch_page(&view.surface, shown, watch);
        } else if !self.parent_geometry_pending.get()
            && !self.synchronized.get()
            && !views.iter().any(|view| {
                view.positioned_by_next_parent_commit
                    || view.resize.synced
                    || view.resize.held.is_some()
            })
        {
            self.parent.commit();
        }
        self.connection.flush().log_err();
    }

    pub(crate) fn set_focused(&self, id: Option<NativeViewId>) {
        self.focused.set(id);
        let Some(host) = &self.host else {
            return;
        };
        let view = id.and_then(|id| {
            self.views
                .borrow()
                .iter()
                .find(|attached| attached.id == id)
                .map(|attached| attached.key as u64)
        });
        host.set_native_keyboard(self.window_handle(), view);
    }

    pub(crate) fn stage_parent_geometry(&self) {
        self.parent_geometry_pending.set(true);
    }

    pub(crate) fn after_commit(&self) {
        self.parent_geometry_pending.set(false);
        if let Ok(mut views) = self.views.try_borrow_mut() {
            let synchronized = self.synchronized.get();
            for attached in views.iter_mut() {
                let presented = attached.resize.presented();
                let positioned = std::mem::take(&mut attached.positioned_by_next_parent_commit);
                if (presented || positioned)
                    && !synchronized
                    && let Some(subsurface) = &attached.subsurface
                {
                    subsurface.set_desync();
                }
            }
        }
        let Some(host) = &self.host else {
            return;
        };
        let unreported: Vec<(u64, u64)> = {
            let Ok(mut views) = self.views.try_borrow_mut() else {
                return;
            };
            views
                .iter_mut()
                .filter(|attached| !attached.attach_reported && !attached.unplaced)
                .map(|attached| {
                    attached.attach_reported = true;
                    (attached.key as u64, attached.generation)
                })
                .collect()
        };
        for (view, generation) in unreported {
            host.native_view_attached(self.window_handle(), view, generation, true);
        }
    }

    pub(crate) fn cancel_pending_activation(&self) {
        if self.views.borrow().is_empty() {
            return;
        }
        if let Some(host) = &self.host {
            host.set_native_keyboard(self.window_handle(), None);
        }
    }

    pub(crate) fn parent_surface(&self) -> ObjectId {
        self.parent.id()
    }

    pub(crate) fn window_position(
        &self,
        id: NativeViewId,
        local: gpui::Point<gpui::Pixels>,
    ) -> Option<gpui::Point<gpui::Pixels>> {
        let views = self.views.try_borrow().ok()?;
        let placement = views.iter().find(|view| view.id == id)?.placement?;
        let origin = placement.visible.origin;
        Some(gpui::point(
            gpui::px(origin.x as f32) + local.x,
            gpui::px(origin.y as f32) + local.y,
        ))
    }

    pub(crate) fn notify_focused(&self, id: NativeViewId) {
        if focus_notice(self.focused.get(), id) == FocusNotice::AskEngineAgain {
            self.set_focused(Some(id));
            return;
        }
        let Some(mut callback) = self.focused_callback.take() else {
            self.focused.set(Some(id));
            return;
        };
        callback(id);
        let replaced = self.focused_callback.take();
        self.focused_callback.set(replaced.or(Some(callback)));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FocusNotice {
    AskEngineAgain,
    MoveFocus,
}

fn focus_notice(focused: Option<NativeViewId>, noticed: NativeViewId) -> FocusNotice {
    if focused == Some(noticed) {
        FocusNotice::AskEngineAgain
    } else {
        FocusNotice::MoveFocus
    }
}

#[cfg(test)]
mod tests {
    use super::super::window::{FrameCallbacks, FrameHold, HeldFrameStep, held_frame_step};
    use super::*;
    use gpui::{ScaledPixels, size};

    #[test]
    fn a_focus_notice_for_the_focused_page_asks_the_engine_for_the_keyboard_again() {
        let new_page = NativeViewId::for_test(1);
        let split_sibling = NativeViewId::for_test(2);
        assert_eq!(
            focus_notice(Some(new_page), new_page),
            FocusNotice::AskEngineAgain
        );
        assert_eq!(
            focus_notice(Some(new_page), split_sibling),
            FocusNotice::MoveFocus
        );
        assert_eq!(focus_notice(None, new_page), FocusNotice::MoveFocus);
    }

    fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(y)),
            size: size(ScaledPixels(width), ScaledPixels(height)),
        }
    }

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Bounds<i32> {
        Bounds {
            origin: point(x, y),
            size: size(width, height),
        }
    }

    fn view(
        page: Bounds<ScaledPixels>,
        mask: Bounds<ScaledPixels>,
    ) -> (Bounds<ScaledPixels>, Bounds<ScaledPixels>) {
        (page, mask)
    }

    fn native_view_frame(
        (page, mask): (Bounds<ScaledPixels>, Bounds<ScaledPixels>),
        scale: f32,
    ) -> Option<NativeViewFrame> {
        let (id, hb) = (NativeViewId::for_test(1), gpui::HitboxId::placeholder());
        let mask = gpui::ContentMask { bounds: mask };
        let nv = PaintNativeView::new(id, hb, page, mask, Hsla::default());
        super::native_view_frame(&nv, scale)
    }

    #[test]
    fn a_page_inside_its_mask_is_placed_whole_at_its_logical_frame() {
        let placed = native_view_frame(
            view(
                bounds(200.0, 100.0, 1600.0, 1200.0),
                bounds(0.0, 0.0, 4000.0, 4000.0),
            ),
            2.0,
        )
        .unwrap();
        let whole = rect(100, 50, 800, 600);
        assert_eq!(placed.frame, whole);
        assert_eq!(placed.visible, whole);
    }

    #[test]
    fn a_page_cut_by_its_mask_shows_only_the_overlap() {
        let placed = native_view_frame(
            view(
                bounds(0.0, 0.0, 800.0, 600.0),
                bounds(100.0, 50.0, 300.0, 1000.0),
            ),
            1.0,
        )
        .unwrap();
        assert_eq!(placed.frame, rect(0, 0, 800, 600));
        assert_eq!(placed.visible, rect(100, 50, 300, 550));
    }

    #[test]
    fn only_a_new_crop_or_size_waits_for_the_page_to_draw_again() {
        let whole = native_view_frame(
            view(
                bounds(0.0, 0.0, 800.0, 600.0),
                bounds(0.0, 0.0, 4000.0, 4000.0),
            ),
            1.0,
        )
        .unwrap();
        let moved = native_view_frame(
            view(
                bounds(40.0, 0.0, 800.0, 600.0),
                bounds(0.0, 0.0, 4000.0, 4000.0),
            ),
            1.0,
        )
        .unwrap();
        let cropped = native_view_frame(
            view(
                bounds(0.0, 0.0, 800.0, 600.0),
                bounds(240.0, 0.0, 4000.0, 4000.0),
            ),
            1.0,
        )
        .unwrap();
        let narrowed = native_view_frame(
            view(
                bounds(0.0, 0.0, 800.0, 600.0),
                bounds(0.0, 0.0, 560.0, 4000.0),
            ),
            1.0,
        )
        .unwrap();
        assert!(!page_redrawn_after(whole, moved));
        assert!(page_redrawn_after(whole, cropped));
        assert!(page_redrawn_after(cropped, whole));
        assert!(page_redrawn_after(whole, narrowed));
    }

    #[test]
    fn a_page_outside_its_mask_or_with_no_size_is_parked() {
        assert!(
            native_view_frame(
                view(
                    bounds(0.0, 0.0, 800.0, 600.0),
                    bounds(900.0, 0.0, 100.0, 100.0)
                ),
                1.0
            )
            .is_none()
        );
        assert!(
            native_view_frame(
                view(bounds(0.0, 0.0, 0.4, 600.0), bounds(0.0, 0.0, 100.0, 100.0)),
                1.0
            )
            .is_none()
        );
    }

    fn whole(width: i32, height: i32) -> PageShape {
        PageShape {
            size: size(width, height),
            crop: Bounds {
                origin: point(0, 0),
                size: size(width, height),
            },
        }
    }

    #[test]
    fn a_page_whose_crop_changes_waits_like_one_that_resizes() {
        let start = std::time::Instant::now();
        let whole_page = whole(1000, 600);
        let mut cropped = whole_page;
        cropped.crop.origin.x = 40;
        cropped.crop.size.width = 960;
        let mut wait = ResizeWait::default();
        assert_eq!(
            wait.step(Some(whole_page), cropped, 3, start),
            ResizeStep::Place(3, start + RESIZE_WAIT_CAP)
        );
        wait.committed(3);
        assert_eq!(
            wait.step(Some(whole_page), cropped, 4, start),
            ResizeStep::Present
        );
    }

    #[test]
    fn a_page_resize_presents_only_once_the_page_committed_its_newest_size() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let small = whole(800, 600);
        let wide = whole(1000, 600);
        let mut wait = ResizeWait::default();
        assert_eq!(wait.step(None, wide, 1, at(0)), ResizeStep::Present);
        assert_eq!(wait.step(Some(wide), wide, 1, at(0)), ResizeStep::Present);
        assert_eq!(
            wait.step(Some(small), wide, 4, at(0)),
            ResizeStep::Place(4, at(100))
        );
        assert_eq!(
            wait.step(Some(small), wide, 5, at(16)),
            ResizeStep::Wait(at(100)),
            "a page that hasn't committed the new size holds the frame"
        );
        wait.committed(3);
        assert_eq!(
            wait.step(Some(small), wide, 5, at(33)),
            ResizeStep::Wait(at(100)),
            "a commit of an older placement never releases the hold"
        );
        wait.committed(4);
        assert_eq!(wait.step(Some(small), wide, 5, at(40)), ResizeStep::Present);
        assert!(wait.presented());

        let mut toggled = ResizeWait::default();
        assert_eq!(
            toggled.step(Some(small), wide, 7, at(0)),
            ResizeStep::Place(7, at(100))
        );
        assert_eq!(
            toggled.step(Some(small), small, 8, at(10)),
            ResizeStep::Present,
            "toggling back to the shown size presents at once"
        );
        assert_eq!(
            toggled.step(Some(small), wide, 9, at(20)),
            ResizeStep::Place(9, at(120))
        );
        toggled.committed(7);
        assert_eq!(
            toggled.step(Some(small), wide, 10, at(30)),
            ResizeStep::Wait(at(120)),
            "the newest placement wins over a stale commit at the same size"
        );
    }

    #[test]
    fn a_page_that_never_commits_costs_one_capped_wait_until_it_commits_again() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let small = whole(800, 600);
        let wide = whole(1000, 600);
        let mut hung = ResizeWait::default();
        assert_eq!(
            hung.step(Some(small), wide, 1, at(0)),
            ResizeStep::Place(1, at(100))
        );
        assert_eq!(
            hung.step(Some(small), wide, 2, at(99)),
            ResizeStep::Wait(at(100))
        );
        assert_eq!(hung.step(Some(small), wide, 2, at(100)), ResizeStep::GaveUp);
        assert_eq!(
            hung.step(Some(wide), small, 2, at(120)),
            ResizeStep::Present,
            "a crashed or hung page never holds another frame"
        );
        assert_eq!(
            hung.step(Some(small), wide, 2, at(140)),
            ResizeStep::Present
        );
        hung.committed(2);
        assert_eq!(
            hung.step(Some(wide), small, 3, at(160)),
            ResizeStep::Present,
            "a page that missed its cap is shown live for the rest of that motion"
        );
        assert_eq!(
            hung.step(Some(small), wide, 3, at(261)),
            ResizeStep::Place(3, at(361)),
            "a page that commits again is waited for again once the size has settled"
        );
    }

    #[test]
    fn a_resize_that_moves_on_never_holds_past_the_cap_from_when_its_hold_began() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let shown = whole(800, 600);
        let mut drag = ResizeWait::default();
        assert_eq!(
            drag.step(Some(shown), whole(810, 600), 1, at(0)),
            ResizeStep::Place(1, at(100))
        );
        for ms in (16..400).step_by(16) {
            let width = 810 + ms as i32;
            let step = drag.step(Some(shown), whole(width, 600), 2, at(ms));
            assert!(
                !matches!(step, ResizeStep::Wait(until) if until > at(100)),
                "{ms} ms: a moving target never waits past the first hold's cap: {step:?}"
            );
        }
    }

    #[test]
    fn a_page_waiting_on_another_page_leaves_live_mode_once_its_size_settles() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let mut wait = ResizeWait::default();
        assert_eq!(
            wait.step(Some(whole(800, 600)), whole(810, 600), 1, at(0)),
            ResizeStep::Place(1, at(100))
        );
        assert_eq!(
            wait.step(Some(whole(800, 600)), whole(820, 600), 2, at(16)),
            ResizeStep::Present
        );
        for ms in [33, 50, 66, 83, 100] {
            assert_eq!(
                wait.step(Some(whole(800, 600)), whole(820, 600), 2, at(ms)),
                ResizeStep::Present,
                "{ms} ms: retries while another page holds the window"
            );
        }
        assert_eq!(
            wait.step(Some(whole(820, 600)), whole(1000, 600), 3, at(117)),
            ResizeStep::Place(3, at(217)),
            "retries of an unchanged size never extend live mode, so the next change is held"
        );
    }

    #[test]
    fn a_page_that_keeps_resizing_is_shown_live_until_it_settles() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let mut drag = ResizeWait::default();
        assert_eq!(
            drag.step(Some(whole(800, 600)), whole(810, 600), 1, at(0)),
            ResizeStep::Place(1, at(100))
        );
        assert_eq!(
            drag.step(Some(whole(800, 600)), whole(820, 600), 2, at(16)),
            ResizeStep::Present,
            "a size that moves on before the page commits is never waited for"
        );
        assert!(
            !drag.presented(),
            "a page is never synchronized for a size it never committed"
        );
        assert_eq!(
            drag.step(Some(whole(820, 600)), whole(830, 600), 2, at(33)),
            ResizeStep::Present
        );
        assert_eq!(
            drag.step(Some(whole(830, 600)), whole(830, 600), 2, at(50)),
            ResizeStep::Present
        );
        assert_eq!(
            drag.step(Some(whole(830, 600)), whole(840, 600), 2, at(120)),
            ResizeStep::Present,
            "a pause shorter than the wait cap keeps the drag live"
        );
        assert!(!drag.presented());
        assert_eq!(
            drag.step(Some(whole(840, 600)), whole(1000, 600), 3, at(221)),
            ResizeStep::Place(3, at(321)),
            "a resize after the drag settled waits for the page again"
        );
    }

    #[test]
    fn a_page_that_keeps_up_with_a_slide_is_waited_for_at_every_size() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let mut slide = ResizeWait::default();
        let mut shown = whole(1000, 600);
        for (frame, now) in (0..12).zip((0..).step_by(16)) {
            let target = whole(990 - frame * 10, 600);
            let seq = frame as u64 + 1;
            let until = at(now + if frame == 0 { 100 } else { 50 });
            assert_eq!(
                slide.step(Some(shown), target, seq, at(now)),
                ResizeStep::Place(seq, until),
                "frame {frame} is held for the page"
            );
            assert_eq!(
                slide.step(Some(shown), target, seq + 1, at(now + 5)),
                ResizeStep::Wait(until)
            );
            assert!(slide.committed(seq));
            assert_eq!(
                slide.step(Some(shown), target, seq + 1, at(now + 12)),
                ResizeStep::Present
            );
            assert!(slide.presented());
            shown = target;
        }
    }

    #[test]
    fn a_page_that_falls_behind_a_slide_costs_one_short_wait_and_then_is_shown_live() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let mut slide = ResizeWait::default();
        assert_eq!(
            slide.step(Some(whole(1000, 600)), whole(990, 600), 1, at(0)),
            ResizeStep::Place(1, at(100))
        );
        slide.committed(1);
        assert_eq!(
            slide.step(Some(whole(1000, 600)), whole(990, 600), 2, at(90)),
            ResizeStep::Present
        );
        slide.presented();
        assert_eq!(
            slide.step(Some(whole(990, 600)), whole(980, 600), 2, at(91)),
            ResizeStep::Place(2, at(141))
        );
        assert_eq!(
            slide.step(Some(whole(990, 600)), whole(980, 600), 3, at(141)),
            ResizeStep::GaveUp
        );
        for (frame, now) in (0..12).zip((157..).step_by(16)) {
            slide.committed(3 + frame as u64);
            assert_eq!(
                slide.step(
                    Some(whole(980 - frame * 10, 600)),
                    whole(970 - frame * 10, 600),
                    40,
                    at(now)
                ),
                ResizeStep::Present,
                "{now} ms: a slow page never makes the rest of the slide stutter"
            );
        }
    }

    #[derive(Clone, Copy)]
    enum SlideEvent {
        Moves,
        PageCommits,
        Callback,
        Time,
    }

    const CALLBACK_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(75);

    #[derive(Clone)]
    struct Slide {
        start: std::time::Instant,
        now: std::time::Instant,
        wait: ResizeWait,
        target: i32,
        shown: i32,
        page: i32,
        placed: Option<(u64, i32)>,
        seq: u64,
        held: Option<(i32, std::time::Instant)>,
        ahead: bool,
        frames: FrameCallbacks<u32>,
        hold: FrameHold,
        timers: Vec<std::time::Instant>,
        presents: u32,
        presents_since_callback: u32,
        missed: bool,
    }

    impl Slide {
        fn new() -> Self {
            let start = std::time::Instant::now();
            Self {
                start,
                now: start,
                wait: ResizeWait::default(),
                target: 1000,
                shown: 1000,
                page: 1000,
                placed: None,
                seq: 0,
                held: None,
                ahead: false,
                frames: FrameCallbacks::default(),
                hold: FrameHold::default(),
                timers: Vec::new(),
                presents: 0,
                presents_since_callback: 0,
                missed: false,
            }
        }

        fn hold(&mut self, width: i32) -> Option<std::time::Instant> {
            match self.wait.step(
                Some(whole(self.shown, 600)),
                whole(width, 600),
                self.seq + 1,
                self.now,
            ) {
                ResizeStep::Present => None,
                ResizeStep::GaveUp => {
                    self.missed = true;
                    None
                }
                ResizeStep::Wait(until) => Some(until),
                ResizeStep::Place(seq, until) => {
                    self.seq = seq;
                    self.placed = Some((seq, width));
                    self.missed = false;
                    Some(until)
                }
            }
        }

        fn settle(&mut self) {
            loop {
                if self.held.is_none() {
                    let may_draw = !self.frames.is_waiting() || self.ahead;
                    self.ahead = false;
                    if !may_draw || self.shown == self.target {
                        return;
                    }
                    self.held = Some((self.target, self.now));
                }
                let Some((width, drawn_at)) = self.held else {
                    return;
                };
                let pages = self.hold(width);
                if let Some(until) = pages {
                    assert!(until > self.now && until <= self.now + RESIZE_WAIT_CAP);
                }
                let recovers_at = self.frames.recovers_at(drawn_at, Some(CALLBACK_TIMEOUT));
                if let HeldFrameStep::Wait(until) =
                    held_frame_step(pages, self.frames.is_waiting(), recovers_at, self.now)
                {
                    if let Some(until) = until {
                        let delay = self.hold.timer_for(until, self.now);
                        self.timers.extend(delay.map(|delay| self.now + delay));
                        assert!(
                            self.timers.iter().any(|at| *at <= until),
                            "nothing wakes a held frame by its deadline"
                        );
                    }
                    return;
                }
                assert!(
                    self.page == width || self.missed,
                    "the window showed {width} while the page was {}",
                    self.page
                );
                self.wait.presented();
                self.held = None;
                self.shown = width;
                self.ahead = true;
                self.presents += 1;
                self.frames.present(self.presents);
                self.presents_since_callback += 1;
                assert!(
                    self.presents_since_callback <= 2,
                    "a compositor that sends no callback gets one recovery frame, never a stream"
                );
            }
        }

        fn apply(&mut self, event: SlideEvent) {
            let wakes = match event {
                SlideEvent::Moves => {
                    self.target -= 10;
                    true
                }
                SlideEvent::PageCommits => self.placed.take().is_some_and(|(seq, width)| {
                    self.page = width;
                    self.wait.committed(seq)
                }),
                SlideEvent::Callback => {
                    let newest = self.presents;
                    let done = self.frames.done(&newest);
                    if done {
                        self.presents_since_callback = 0;
                    }
                    done
                }
                SlideEvent::Time => {
                    self.now += std::time::Duration::from_millis(25);
                    let waiting = self.timers.len();
                    self.timers.retain(|at| *at > self.now);
                    let fired = self.timers.len() < waiting;
                    if fired {
                        self.hold.timer_fired();
                    }
                    fired
                }
            };
            if wakes {
                self.settle();
            }
        }
    }

    #[test]
    fn every_order_of_moves_commits_callbacks_and_time_keeps_the_page_and_window_in_step() {
        use SlideEvent::*;
        let mut slides = vec![(Slide::new(), 0)];
        let mut explored = 0;
        while let Some((slide, depth)) = slides.pop() {
            explored += 1;
            let mut hung = slide.clone();
            for _ in 0..12 {
                hung.apply(Callback);
                hung.apply(Time);
            }
            assert_eq!(
                hung.shown,
                hung.target,
                "a page that never commits leaves the window stuck after {:?}",
                slide.now - slide.start
            );
            let mut silent = slide.clone();
            for _ in 0..12 {
                silent.apply(Moves);
                silent.apply(PageCommits);
                silent.apply(Time);
            }
            if depth < 8 {
                for event in [Moves, PageCommits, Callback, Time] {
                    let mut next = slide.clone();
                    next.apply(event);
                    slides.push((next, depth + 1));
                }
            }
        }
        assert_eq!(explored, 87_381);
    }

    #[test]
    fn a_page_is_synchronized_only_once_it_commits_the_held_size() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let mut wait = ResizeWait::default();
        assert_eq!(
            wait.step(Some(whole(800, 600)), whole(1000, 600), 5, at(0)),
            ResizeStep::Place(5, at(100))
        );
        assert!(
            !wait.committed(4),
            "an old-size frame Chromium had queued commits unsynchronized, so it never waits on GPUI"
        );
        assert_eq!(
            wait.step(Some(whole(800, 600)), whole(1000, 600), 6, at(16)),
            ResizeStep::Wait(at(100))
        );
        assert!(wait.committed(5), "the held size synchronizes the page");
        assert!(!wait.committed(5));
        assert_eq!(
            wait.step(Some(whole(800, 600)), whole(1000, 600), 6, at(20)),
            ResizeStep::Present
        );
        assert!(
            wait.presented(),
            "the page leaves synchronized mode once presented"
        );
        assert!(!wait.presented());

        let mut hung = ResizeWait::default();
        assert_eq!(
            hung.step(Some(whole(800, 600)), whole(1000, 600), 1, at(0)),
            ResizeStep::Place(1, at(100))
        );
        assert_eq!(
            hung.step(Some(whole(800, 600)), whole(1000, 600), 2, at(100)),
            ResizeStep::GaveUp
        );
        assert!(
            !hung.presented(),
            "a page given up on was never synchronized, so nothing it commits later waits on GPUI"
        );
    }

    fn page(frame: Bounds<i32>, visible: Bounds<i32>) -> NativeViewFrame {
        NativeViewFrame {
            frame,
            visible,
            scale: 1.0,
            radii: gpui::Corners::default(),
        }
    }

    #[test]
    fn only_a_view_over_another_page_asks_the_engine_for_round_corners() {
        let rounded = |x: i32, width: i32| NativeViewFrame {
            radii: gpui::Corners::all(12.),
            ..page(rect(x, 0, width, 300), rect(x, 0, width, 300))
        };
        let (tab, popup, beside) = (rounded(200, 800), rounded(100, 340), rounded(1000, 300));
        let pages = [tab, popup, beside];
        assert_eq!(
            [0, 1, 2].map(|index| square_where_no_page_is_beneath(&pages, index)),
            [
                gpui::Corners::default(),
                gpui::Corners::all(12.),
                gpui::Corners::default()
            ],
            "the page under a popup shows at the popup's corners; the window covers the others"
        );
    }

    #[test]
    fn a_page_never_sticks_out_of_a_round_window_and_is_square_where_it_need_not_be_round() {
        let shape = WindowShape {
            area: rect(0, 0, 400, 300),
            square_area: rect(5, 5, 390, 290),
            radii: gpui::Corners::all(16.),
        };
        let inside = |x: f32, y: f32, radius: f32, slack: f32| {
            let (dx, dy) = ((radius - x).max(0.), (radius - y).max(0.));
            dx * dx + dy * dy <= (radius + slack) * (radius + slack)
        };
        for left in 0..=20 {
            for top in 0..=20 {
                let page = rect(left, top, 200, 200);
                let radii = shape.corners_for(page);
                assert_eq!(
                    [radii.top_right, radii.bottom_right, radii.bottom_left],
                    [0.; 3],
                    "only the corner at the window's corner is round"
                );
                let square_fits = inside(left as f32, top as f32, 16., 0.);
                assert_eq!(radii.top_left == 0., square_fits, "{left},{top}: {radii:?}");
                for x in 0..=80 {
                    for y in 0..=80 {
                        let (x, y) = (x as f32 / 4., y as f32 / 4.);
                        assert!(
                            !inside(x, y, radii.top_left, 0.)
                                || inside(x + left as f32, y + top as f32, 16., 0.01),
                            "{left},{top}: {x},{y} is on the page and off the window"
                        );
                    }
                }
            }
        }
        assert_eq!(shape.corners_for(shape.area), gpui::Corners::all(16.));
        assert_eq!(
            shape.corners_for(rect(150, 0, 250, 300)),
            gpui::Corners {
                top_right: 16.,
                bottom_right: 16.,
                ..Default::default()
            },
            "a page beside the sidebar is round on the window's side only"
        );
        assert_eq!(
            shape.corners_for(rect(8, 8, 384, 284)),
            gpui::Corners::default()
        );
        let tiled = WindowShape {
            radii: gpui::Corners {
                top_left: 16.,
                ..Default::default()
            },
            ..shape
        };
        assert_eq!(
            tiled.corners_for(shape.area),
            tiled.radii,
            "a tiled edge keeps square corners"
        );
    }

    #[test]
    fn the_engine_gets_the_radii_of_the_hole_in_logical_pixels() {
        let (id, hitbox) = (NativeViewId::for_test(1), gpui::HitboxId::placeholder());
        let at = bounds(30., 30., 600., 450.);
        let mut popup = PaintNativeView::new(
            id,
            hitbox,
            at,
            gpui::ContentMask { bounds: at },
            Hsla::default(),
        );
        popup.hole_corner_radii = gpui::Corners::all(ScaledPixels(18.));
        let radii =
            |popup: &PaintNativeView| super::native_view_frame(popup, 1.5).expect("placed").radii;
        assert_eq!(radii(&popup), gpui::Corners::all(12.));
        popup.hole_corner_radii = gpui::Corners::default();
        assert_eq!(radii(&popup), gpui::Corners::default());
    }

    #[test]
    fn chromium_crops_a_page_only_where_the_window_cannot_cover_it() {
        let window = Some(rect(0, 0, 1280, 1024));
        let sliding_under_the_sidebar = page(rect(9, 9, 1262, 1006), rect(120, 9, 1151, 1006));
        assert_eq!(
            crop_where_uncovered(&[sliding_under_the_sidebar], 0, window),
            page(rect(9, 9, 1262, 1006), rect(9, 9, 1262, 1006)),
            "the window draws over the hidden part, so the page keeps its size and place"
        );
        let past_the_edge = page(rect(-200, 0, 800, 600), rect(0, 0, 600, 600));
        assert_eq!(
            crop_where_uncovered(&[past_the_edge], 0, window),
            past_the_edge,
            "a subsurface is never clipped to its window, so Chromium crops it"
        );
        let left = page(rect(0, 0, 700, 600), rect(0, 0, 640, 600));
        let right = page(rect(640, 0, 640, 600), rect(640, 0, 640, 600));
        assert_eq!(
            crop_where_uncovered(&[left, right], 0, window),
            left,
            "a page reaching under another page keeps its crop"
        );
        assert_eq!(crop_where_uncovered(&[left, right], 1, window), right);
        assert_eq!(
            crop_where_uncovered(&[sliding_under_the_sidebar], 0, None),
            sliding_under_the_sidebar
        );
    }

    #[derive(Default)]
    struct RecordingHost {
        tasks: RefCell<Vec<Box<dyn FnOnce()>>>,
        placed: RefCell<Vec<(u64, NativeViewFrame, u64)>>,
        shown_now: RefCell<Vec<bool>>,
        cuts: RefCell<Option<wl_surface::WlSurface>>,
        gone: RefCell<Vec<u64>>,
    }

    impl HostLoop for RecordingHost {
        fn settle_native_view_notices(&self) {
            for page in self.gone.take() {
                handle_notice(NativeViewNotice::Gone(page));
            }
        }

        fn watch_fd(
            &self,
            _fd: std::os::fd::RawFd,
            _interest: crate::linux::FdInterest,
            _callback: Box<dyn FnMut()>,
        ) -> anyhow::Result<crate::linux::HostWatch> {
            Ok(crate::linux::HostWatch(0))
        }

        fn unwatch(&self, _watch: crate::linux::HostWatch) {}

        fn post_task(&self, _delay: std::time::Duration, task: Box<dyn FnOnce()>) {
            self.tasks.borrow_mut().push(task);
        }

        fn request_quit(&self) {}

        fn place_native_view(
            &self,
            _window: u64,
            view: u64,
            placement: NativeViewFrame,
            seq: u64,
            shown_now: bool,
        ) {
            self.placed.borrow_mut().push((view, placement, seq));
            self.shown_now.borrow_mut().push(shown_now);
            if shown_now && let Some(page) = &*self.cuts.borrow() {
                page.commit();
            }
        }
    }

    fn views_with_one_page(
        host: Rc<RecordingHost>,
    ) -> (
        Rc<WaylandNativeViews>,
        NativeViewId,
        std::os::unix::net::UnixStream,
    ) {
        let (client, server) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let queue = connection.new_event_queue::<WaylandClientStatePtr>();
        let inert = || wl_surface::WlSurface::inert(connection.backend().downgrade());
        let views = WaylandNativeViews::new(
            connection.clone(),
            inert(),
            None,
            queue.handle(),
            Some(host),
            None,
        );
        let id = NativeViewId::for_test(1);
        views.views.borrow_mut().push(AttachedView {
            id,
            generation: 1,
            key: 77,
            unplaced: true,
            attach_reported: false,
            subsurface: None,
            surface: inert(),
            placement: None,
            placements_sent: 0,
            sent: None,
            placement_unshown: None,
            niri_watch: None,
            resize: ResizeWait::default(),
            positioned_by_next_parent_commit: false,
        });
        (views, id, server)
    }

    fn placed_at(id: NativeViewId, width: i32) -> Vec<(NativeViewId, NativeViewFrame, Hsla)> {
        vec![(
            id,
            page(rect(9, 9, width, 600), rect(9, 9, width, 600)),
            Hsla::default(),
        )]
    }

    #[test]
    fn shrinking_a_wayland_window_sends_whole_pixel_page_sizes_to_chromium() {
        let host = Rc::new(RecordingHost::default());
        let (views, id, _server) = views_with_one_page(host.clone());
        let scale = 1.25;
        views.set_scale(scale);

        let draw = |width, height, resizing| {
            views.set_synchronized(resizing);
            views.set_window_area(rect(0, 0, width, height));
            let slot = rect(5, 110, width - 10, height - 115);
            let frame = slot.map(|n| ScaledPixels(n as f32 * scale));
            let mut scene = Scene::default();
            scene.insert_primitive(PaintNativeView::new(
                id,
                gpui::HitboxId::placeholder(),
                frame,
                gpui::ContentMask { bounds: frame },
                Hsla::default(),
            ));
            scene.finish();
            views.place_pages(views.page_placements(&scene));
            views.after_commit();

            host.placed.borrow().last().unwrap().1
        };

        draw(1280, 820, false);
        for resizing in [true, false] {
            let sent = draw(841, 812, resizing);
            assert_eq!(sent.frame, rect(5, 110, 832, 700));
            assert_eq!(sent.visible, sent.frame);
            assert_eq!(
                sent.frame.size.map(|n| n as f32 * sent.scale),
                size(1040., 875.)
            );
        }
    }

    #[test]
    fn the_engine_hears_which_sizes_the_window_shows_without_waiting_for_the_page() {
        let host = Rc::new(RecordingHost::default());
        let (views, id, _server) = views_with_one_page(host.clone());
        let told = || host.shown_now.take();
        let start = std::time::Instant::now();

        for width in [1200, 1100, 1000] {
            views.place_pages(placed_at(id, width));
        }
        assert_eq!(told(), [true; 3], "an interactive resize waits for nothing");

        views.hold_pages(&placed_at(id, 900), start);
        assert_eq!(told(), [false], "a held size isn't shown yet");
        let held = host.placed.borrow().last().unwrap().2;
        views.note_committed(id, held);
        views.place_pages(placed_at(id, 900));
        assert!(
            told().is_empty(),
            "the page itself drew the size that is shown"
        );
        views.after_commit();

        views.hold_pages(&placed_at(id, 800), start);
        views.hold_pages(&placed_at(id, 800), start + RESIZE_WAIT_CAP);
        assert_eq!(told(), [false]);
        views.place_pages(placed_at(id, 800));
        assert_eq!(
            told(),
            [true],
            "a page that missed the wait is shown anyway"
        );
        let placed = host.placed.borrow();
        assert_eq!(placed.last(), placed.get(placed.len() - 2));
    }

    #[test]
    fn toggling_back_before_the_page_commits_sends_chromium_the_shown_size_again() {
        let host = Rc::new(RecordingHost::default());
        let (views, id, _server) = views_with_one_page(host.clone());
        let start = std::time::Instant::now();
        let narrow = placed_at(id, 1031);
        let wide = placed_at(id, 1262);

        assert_eq!(views.hold_pages(&narrow, start), None);
        views.place_pages(narrow.clone());
        assert_eq!(
            views.hold_pages(&wide, start),
            Some(start + RESIZE_WAIT_CAP)
        );
        assert_eq!(views.hold_pages(&narrow, start), None);
        views.place_pages(narrow.clone());

        let placed = host.placed.borrow().clone();
        let widths: Vec<i32> = placed
            .iter()
            .map(|(_, placement, _)| placement.frame.size.width)
            .collect();
        assert_eq!(
            widths,
            vec![1031, 1262, 1031],
            "Chromium is told the cancelled size and then the shown one again"
        );
        assert!(
            placed.windows(2).all(|pair| pair[1].2 > pair[0].2),
            "every placement carries a newer sequence than the one before"
        );
        let (_, last, _) = placed.last().unwrap();
        assert_eq!(
            last.frame, narrow[0].1.frame,
            "the engine's last placement is the layout GPUI shows"
        );
        views.note_committed(id, placed[1].2);
        assert!(
            !views.views.borrow()[0].resize.synced,
            "a commit of the cancelled size never synchronizes the page"
        );
    }

    #[test]
    fn a_page_moved_to_another_window_never_takes_a_sequence_a_notice_from_its_old_window_could_release()
     {
        let first_host = Rc::new(RecordingHost::default());
        let second_host = Rc::new(RecordingHost::default());
        let (first, id, _first_server) = views_with_one_page(first_host.clone());
        let (second, _, _second_server) = views_with_one_page(second_host.clone());
        let start = std::time::Instant::now();
        for width in [800, 900, 1000, 1100] {
            first.place_pages(placed_at(id, width));
        }
        let old_window = first_host.placed.borrow().last().unwrap().2;
        second.place_pages(placed_at(id, 800));
        assert_eq!(
            second.hold_pages(&placed_at(id, 1000), start),
            Some(start + RESIZE_WAIT_CAP)
        );
        let new_window = second_host.placed.borrow().last().unwrap().2;
        assert!(new_window > old_window);
        second.note_committed(id, old_window);
        assert_eq!(
            second.hold_pages(&placed_at(id, 1000), start),
            Some(start + RESIZE_WAIT_CAP),
            "a commit the old window placed never releases the new window's hold"
        );
    }

    #[test]
    fn a_reattached_page_never_takes_a_sequence_an_old_notice_could_release() {
        let host = Rc::new(RecordingHost::default());
        let (views, id, _server) = views_with_one_page(host.clone());
        let start = std::time::Instant::now();
        views.place_pages(placed_at(id, 800));
        views.hold_pages(&placed_at(id, 1000), start);
        let before = host.placed.borrow().last().unwrap().2;
        {
            let mut attached = views.views.borrow_mut();
            attached[0].placement = None;
            attached[0].sent = None;
            attached[0].placements_sent = 0;
            attached[0].resize = ResizeWait::default();
        }
        views.place_pages(placed_at(id, 800));
        assert_eq!(
            views.hold_pages(&placed_at(id, 1000), start),
            Some(start + RESIZE_WAIT_CAP)
        );
        let after = host.placed.borrow().last().unwrap().2;
        assert!(after > before);
        views.note_committed(id, before);
        assert_eq!(
            views.hold_pages(&placed_at(id, 1000), start),
            Some(start + RESIZE_WAIT_CAP),
            "a notice for the earlier attachment's placement never releases the new hold"
        );
    }

    #[test]
    fn a_frame_held_for_a_page_that_went_away_is_no_longer_current() {
        let host = Rc::new(RecordingHost::default());
        let (views, id, _server) = views_with_one_page(host);
        let held = placed_at(id, 1000);
        views.place_pages(placed_at(id, 800));
        assert!(views.hosts_every(&held));
        views.detach(id);
        assert!(!views.hosts_every(&held));
        assert!(views.hosts_every(&Vec::new()));
    }

    struct RegistryOnly;

    wayland_client::delegate_noop!(RegistryOnly: ignore wayland_client::protocol::wl_registry::WlRegistry);

    fn requests_sent(server: &mut std::os::unix::net::UnixStream) -> Vec<(u32, u32, Vec<u32>)> {
        server.set_nonblocking(true).unwrap();
        let mut bytes = Vec::new();
        let _ = std::io::Read::read_to_end(server, &mut bytes);
        let words: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_ne_bytes(*word))
            .collect();
        let mut requests = Vec::new();
        let mut at = 0;
        while at + 2 <= words.len() {
            let end = at + (words[at + 1] >> 16) as usize / 4;
            requests.push((
                words[at],
                words[at + 1] & 0xffff,
                words[at + 2..end].to_vec(),
            ));
            at = end;
        }
        requests
    }

    #[test]
    fn a_page_chromium_destroyed_is_let_go_before_its_surface_is_used_again() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let registry_queue = connection.new_event_queue::<RegistryOnly>();
        let queue = connection.new_event_queue::<WaylandClientStatePtr>();
        let qh = queue.handle();
        let registry = connection
            .display()
            .get_registry(&registry_queue.handle(), ());
        let compositor: wl_compositor::WlCompositor = registry.bind(1, 4, &qh, ());
        let subcompositor: wl_subcompositor::WlSubcompositor = registry.bind(2, 1, &qh, ());
        let parent = compositor.create_surface(&qh, ());
        let page = compositor.create_surface(&qh, ());
        let host = Rc::new(RecordingHost::default());
        let views = WaylandNativeViews::new(
            connection.clone(),
            parent,
            Some(subcompositor.clone()),
            qh,
            Some(host.clone()),
            None,
        );
        let id = NativeViewId::for_test(1);
        let address = page.id().as_ptr();
        let _attachment = views
            .attach(id, NonNull::new(address.cast()).unwrap())
            .unwrap();
        views.place_pages(placed_at(id, 800));
        connection.flush().unwrap();
        requests_sent(&mut server);
        let placed = host.placed.borrow().len();
        let page_object = page.id().protocol_id();

        page.destroy();
        host.gone.borrow_mut().push(address as usize as u64);
        views.place_pages(placed_at(id, 1000));
        connection.flush().unwrap();

        assert!(!views.has_views());
        assert_eq!(host.placed.borrow().len(), placed);
        let after: Vec<(u32, u32, Vec<u32>)> = requests_sent(&mut server)
            .into_iter()
            .filter(|(object, _, args)| *object == page_object || args.contains(&page_object))
            .collect();
        assert_eq!(
            after,
            vec![(page_object, 0, Vec::new())],
            "the only request naming the page is the one that destroyed it"
        );
    }

    #[test]
    fn hidden_pages_and_an_empty_backdrop_unmap_instead_of_parking_outside_the_window() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let registry_queue = connection.new_event_queue::<RegistryOnly>();
        let queue = connection.new_event_queue::<WaylandClientStatePtr>();
        let qh = queue.handle();
        let registry = connection
            .display()
            .get_registry(&registry_queue.handle(), ());
        let compositor: wl_compositor::WlCompositor = registry.bind(1, 4, &qh, ());
        let subcompositor: wl_subcompositor::WlSubcompositor = registry.bind(2, 1, &qh, ());
        let viewporter: wp_viewporter::WpViewporter = registry.bind(3, 1, &qh, ());
        let shm: wl_shm::WlShm = registry.bind(4, 1, &qh, ());
        let parent = compositor.create_surface(&qh, ());
        let page = compositor.create_surface(&qh, ());
        let views = WaylandNativeViews::new(
            connection.clone(),
            parent.clone(),
            Some(subcompositor.clone()),
            qh,
            None,
            Some(BackdropGlobals {
                compositor,
                viewporter,
                single_pixel_buffer: None,
                shm,
            }),
        );
        let id = NativeViewId::for_test(1);
        let attachment = views
            .attach(id, NonNull::new(page.id().as_ptr().cast()).unwrap())
            .unwrap();
        for _ in 0..2 {
            views.place_pages(placed_at(id, 800));
            views.place_pages(Vec::new());
        }
        connection.flush().unwrap();
        let requests = requests_sent(&mut server);
        drop(attachment);

        let subcompositor = subcompositor.id().protocol_id();
        let (parent, page) = (parent.id().protocol_id(), page.id().protocol_id());
        let created: Vec<(u32, u32)> = requests
            .iter()
            .filter(|(object, opcode, _)| *object == subcompositor && *opcode == 1)
            .map(|(_, _, args)| (args[0], args[1]))
            .collect();
        let sent_to = |object: u32, opcode: u32| -> Vec<&Vec<u32>> {
            requests
                .iter()
                .filter(|(to, op, _)| *to == object && *op == opcode)
                .map(|(_, _, args)| args)
                .collect()
        };
        for (subsurface, _) in &created {
            for position in sent_to(*subsurface, 1) {
                assert!(
                    (position[0] as i32) >= 0 && (position[1] as i32) >= 0,
                    "a subsurface parked at {:?} stretches the window the compositor sees",
                    (position[0] as i32, position[1] as i32)
                );
            }
        }
        let pages: Vec<u32> = created
            .iter()
            .filter(|(_, surface)| *surface == page)
            .map(|(subsurface, _)| *subsurface)
            .collect();
        assert_eq!(pages.len(), 2, "each showing maps the page again");
        for subsurface in &pages {
            assert_eq!(sent_to(*subsurface, 0).len(), 1, "each hiding unmaps it");
            assert!(
                sent_to(*subsurface, 3).contains(&&vec![parent]),
                "a page mapped again goes back under the window"
            );
        }
        let backdrop = created
            .iter()
            .find(|(_, surface)| *surface != page)
            .map(|(_, surface)| *surface)
            .expect("a backdrop under the shown page");
        let buffers: Vec<bool> = sent_to(backdrop, 1)
            .iter()
            .map(|args| args[0] != 0)
            .collect();
        assert_eq!(
            buffers,
            [true, false, true, false],
            "the backdrop drops its pixel while no page shows and takes it back after"
        );
    }

    #[test]
    fn a_page_shown_again_lands_in_its_slot_where_a_desync_subsurface_moves_only_when_it_commits() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let registry_queue = connection.new_event_queue::<RegistryOnly>();
        let queue = connection.new_event_queue::<WaylandClientStatePtr>();
        let qh = queue.handle();
        let registry = connection
            .display()
            .get_registry(&registry_queue.handle(), ());
        let compositor: wl_compositor::WlCompositor = registry.bind(1, 4, &qh, ());
        let subcompositor: wl_subcompositor::WlSubcompositor = registry.bind(2, 1, &qh, ());
        let parent = compositor.create_surface(&qh, ());
        let page_surface = compositor.create_surface(&qh, ());
        let views = WaylandNativeViews::new(
            connection.clone(),
            parent.clone(),
            Some(subcompositor.clone()),
            qh,
            None,
            None,
        );
        let id = NativeViewId::for_test(1);
        let attachment = views
            .attach(id, NonNull::new(page_surface.id().as_ptr().cast()).unwrap())
            .unwrap();
        let slot = vec![(
            id,
            page(rect(190, 50, 800, 600), rect(190, 50, 800, 600)),
            Hsla::default(),
        )];
        let present = |placed: Vec<(NativeViewId, NativeViewFrame, Hsla)>| {
            views.place_pages(placed);
            parent.commit();
            views.after_commit();
        };
        for _ in 0..3 {
            present(slot.clone());
            present(Vec::new());
        }
        present(slot.clone());
        present(Vec::new());
        views.set_synchronized(true);
        present(slot.clone());
        connection.flush().unwrap();
        let mut requests = requests_sent(&mut server);
        let subcompositor = subcompositor.id().protocol_id();
        let (parent, page_surface) = (parent.id().protocol_id(), page_surface.id().protocol_id());

        #[derive(Default)]
        struct SmithaySubsurface {
            desync: bool,
            pending: Option<(i32, i32)>,
            shown_at: Option<(i32, i32)>,
        }
        let replay = |requests: &[(u32, u32, Vec<u32>)]| {
            let mut mapped: Vec<(u32, SmithaySubsurface)> = Vec::new();
            for (object, opcode, args) in requests {
                if *object == subcompositor && *opcode == 1 && args[1] == page_surface {
                    mapped.push((args[0], SmithaySubsurface::default()));
                } else if *object == parent && *opcode == 6 {
                    for (_, subsurface) in mapped.iter_mut().filter(|(_, s)| !s.desync) {
                        if let Some(position) = subsurface.pending.take() {
                            subsurface.shown_at = Some(position);
                        }
                    }
                } else if let Some((_, subsurface)) = mapped.iter_mut().find(|(s, _)| s == object) {
                    match opcode {
                        1 => subsurface.pending = Some((args[0] as i32, args[1] as i32)),
                        4 => subsurface.desync = false,
                        5 => subsurface.desync = true,
                        _ => {}
                    }
                }
            }
            mapped
        };
        let during_resize = replay(&requests);
        views.set_synchronized(false);
        connection.flush().unwrap();
        requests.extend(requests_sent(&mut server));
        let after_resize = replay(&requests);
        drop(attachment);

        assert_eq!(
            during_resize.len(),
            5,
            "each switch back to the tab maps its page again"
        );
        for (_, subsurface) in &during_resize {
            assert_eq!(
                subsurface.shown_at,
                Some((190, 50)),
                "the window's commit puts the page in its slot without waiting for a page frame"
            );
        }
        assert!(
            during_resize[3].1.desync,
            "once placed, the page draws on its own again instead of waiting for the window"
        );
        assert!(
            !during_resize[4].1.desync,
            "a page mapped during an interactive resize stays in step with the window"
        );
        assert!(
            after_resize[4].1.desync,
            "the page draws on its own again once the resize ends"
        );
    }

    #[derive(Clone)]
    struct SurfaceTree {
        surfaces: std::collections::HashSet<u32>,
        regions: std::collections::HashSet<u32>,
        regions_with_area: std::collections::HashSet<u32>,
        subsurfaces: HashMap<u32, u32>,
        input: HashMap<u32, u32>,
        region_ops: HashMap<u32, Vec<RegionOp>>,
        input_ops: HashMap<u32, Vec<RegionOp>>,
        attached: HashMap<u32, bool>,
        stack: Vec<u32>,
    }

    type RegionOp = (bool, [i32; 4]);

    impl SurfaceTree {
        fn replay(
            requests: &[(u32, u32, Vec<u32>)],
            compositor: u32,
            subcompositor: u32,
            parent: u32,
        ) -> Self {
            let mut tree = Self {
                surfaces: std::collections::HashSet::new(),
                regions: std::collections::HashSet::new(),
                regions_with_area: std::collections::HashSet::new(),
                subsurfaces: HashMap::new(),
                input: HashMap::new(),
                region_ops: HashMap::new(),
                input_ops: HashMap::new(),
                attached: HashMap::new(),
                stack: vec![parent],
            };
            for (object, opcode, args) in requests {
                let (object, opcode) = (*object, *opcode);
                if object == compositor && opcode == 0 {
                    tree.surfaces.insert(args[0]);
                } else if object == compositor && opcode == 1 {
                    tree.regions.insert(args[0]);
                    tree.region_ops.insert(args[0], Vec::new());
                } else if object == subcompositor && opcode == 1 {
                    tree.subsurfaces.insert(args[0], args[1]);
                    tree.stack.push(args[1]);
                } else if tree.regions.contains(&object) && (opcode == 1 || opcode == 2) {
                    if opcode == 1 {
                        tree.regions_with_area.insert(object);
                    }
                    let rect = [args[0], args[1], args[2], args[3]].map(|word| word as i32);
                    tree.region_ops
                        .entry(object)
                        .or_default()
                        .push((opcode == 1, rect));
                } else if let Some(&surface) = tree.subsurfaces.get(&object) {
                    match opcode {
                        0 => tree.stack.retain(|stacked| *stacked != surface),
                        2 => {
                            tree.stack.retain(|stacked| *stacked != surface);
                            let sibling = tree
                                .stack
                                .iter()
                                .position(|stacked| *stacked == args[0])
                                .expect("placed above a surface in the same tree");
                            tree.stack.insert(sibling + 1, surface);
                        }
                        3 => {
                            tree.stack.retain(|stacked| *stacked != surface);
                            let sibling = tree
                                .stack
                                .iter()
                                .position(|stacked| *stacked == args[0])
                                .expect("placed below a surface in the same tree");
                            tree.stack.insert(sibling, surface);
                        }
                        _ => {}
                    }
                } else if tree.surfaces.contains(&object) {
                    match opcode {
                        1 => {
                            tree.attached.insert(object, args[0] != 0);
                        }
                        5 if args[0] == 0 => {
                            tree.input.remove(&object);
                            tree.input_ops.remove(&object);
                        }
                        5 => {
                            tree.input.insert(object, args[0]);
                            let ops = tree.region_ops.get(&args[0]).cloned().unwrap_or_default();
                            tree.input_ops.insert(object, ops);
                        }
                        _ => {}
                    }
                }
            }
            tree
        }

        fn smithay_surface_under(
            &self,
            parent: u32,
            drawn_by_chromium: &[u32],
            window_takes_point: bool,
        ) -> Option<u32> {
            let mut found = None;
            for &surface in self.stack.iter().rev() {
                if surface == parent {
                    if window_takes_point {
                        found = Some(parent);
                    }
                    continue;
                }
                let mapped = drawn_by_chromium.contains(&surface)
                    || self.attached.get(&surface) == Some(&true);
                if !mapped {
                    continue;
                }
                let takes_point = self
                    .input
                    .get(&surface)
                    .is_none_or(|region| self.regions_with_area.contains(region));
                if takes_point {
                    found = Some(surface);
                }
                if found.is_some() {
                    break;
                }
            }
            found
        }
    }

    #[test]
    fn a_press_the_window_takes_over_a_page_never_falls_through_to_the_page_beneath() {
        let (client, mut server) = std::os::unix::net::UnixStream::pair().unwrap();
        let connection = Connection::from_socket(client).unwrap();
        let registry_queue = connection.new_event_queue::<RegistryOnly>();
        let queue = connection.new_event_queue::<WaylandClientStatePtr>();
        let qh = queue.handle();
        let registry = connection
            .display()
            .get_registry(&registry_queue.handle(), ());
        let compositor: wl_compositor::WlCompositor = registry.bind(1, 4, &qh, ());
        let subcompositor: wl_subcompositor::WlSubcompositor = registry.bind(2, 1, &qh, ());
        let viewporter: wp_viewporter::WpViewporter = registry.bind(3, 1, &qh, ());
        let shm: wl_shm::WlShm = registry.bind(4, 1, &qh, ());
        let parent = compositor.create_surface(&qh, ());
        let page = compositor.create_surface(&qh, ());
        let views = WaylandNativeViews::new(
            connection.clone(),
            parent.clone(),
            Some(subcompositor.clone()),
            qh,
            None,
            Some(BackdropGlobals {
                compositor: compositor.clone(),
                viewporter,
                single_pixel_buffer: None,
                shm,
            }),
        );
        let id = NativeViewId::for_test(1);
        let attachment = views
            .attach(id, NonNull::new(page.id().as_ptr().cast()).unwrap())
            .unwrap();
        let (compositor, subcompositor) = (
            compositor.id().protocol_id(),
            subcompositor.id().protocol_id(),
        );
        let (parent, page) = (parent.id().protocol_id(), page.id().protocol_id());
        let mut requests = Vec::new();
        for showing in 0..2 {
            views.place_pages(placed_at(id, 800));
            connection.flush().unwrap();
            requests.extend(requests_sent(&mut server));
            let tree = SurfaceTree::replay(&requests, compositor, subcompositor, parent);
            assert_eq!(
                tree.smithay_surface_under(parent, &[page], true),
                Some(parent),
                "showing {showing}: a menu drawn over the page takes the press on niri"
            );
            assert_eq!(
                tree.smithay_surface_under(parent, &[page], false),
                Some(page),
                "showing {showing}: the page still takes a press through its hole"
            );
            views.place_pages(Vec::new());
        }
        drop(attachment);
    }

    struct RecordedWindow {
        connection: Connection,
        server: std::os::unix::net::UnixStream,
        views: Rc<WaylandNativeViews>,
        compositor: u32,
        subcompositor: u32,
        parent: u32,
        parent_surface: wl_surface::WlSurface,
        compositor_proxy: wl_compositor::WlCompositor,
        qh: QueueHandle<WaylandClientStatePtr>,
        pages: Vec<(NativeViewId, u32)>,
        requests: Vec<(u32, u32, Vec<u32>)>,
        _attachments: Vec<Box<dyn Any>>,
        _queues: (
            wayland_client::EventQueue<RegistryOnly>,
            wayland_client::EventQueue<WaylandClientStatePtr>,
        ),
    }

    impl RecordedWindow {
        fn with_pages(pages: u64) -> Self {
            Self::with_host(pages, None)
        }

        fn with_host(pages: u64, host: Option<Rc<dyn HostLoop>>) -> Self {
            let (client, server) = std::os::unix::net::UnixStream::pair().unwrap();
            let connection = Connection::from_socket(client).unwrap();
            let registry_queue = connection.new_event_queue::<RegistryOnly>();
            let queue = connection.new_event_queue::<WaylandClientStatePtr>();
            let qh = queue.handle();
            let registry = connection
                .display()
                .get_registry(&registry_queue.handle(), ());
            let compositor: wl_compositor::WlCompositor = registry.bind(1, 4, &qh, ());
            let subcompositor: wl_subcompositor::WlSubcompositor = registry.bind(2, 1, &qh, ());
            let viewporter: wp_viewporter::WpViewporter = registry.bind(3, 1, &qh, ());
            let shm: wl_shm::WlShm = registry.bind(4, 1, &qh, ());
            let parent = compositor.create_surface(&qh, ());
            let surfaces: Vec<_> = (0..pages)
                .map(|_| compositor.create_surface(&qh, ()))
                .collect();
            let views = WaylandNativeViews::new(
                connection.clone(),
                parent.clone(),
                Some(subcompositor.clone()),
                qh.clone(),
                host,
                Some(BackdropGlobals {
                    compositor: compositor.clone(),
                    viewporter,
                    single_pixel_buffer: None,
                    shm,
                }),
            );
            let mut attachments = Vec::new();
            let mut pages = Vec::new();
            for (index, surface) in surfaces.iter().enumerate() {
                let id = NativeViewId::for_test(index as u64 + 1);
                attachments.push(
                    views
                        .attach(id, NonNull::new(surface.id().as_ptr().cast()).unwrap())
                        .unwrap(),
                );
                pages.push((id, surface.id().protocol_id()));
            }
            Self {
                connection,
                server,
                views,
                compositor: compositor.id().protocol_id(),
                subcompositor: subcompositor.id().protocol_id(),
                parent: parent.id().protocol_id(),
                parent_surface: parent,
                compositor_proxy: compositor,
                qh,
                pages,
                requests: Vec::new(),
                _attachments: attachments,
                _queues: (registry_queue, queue),
            }
        }

        fn tree(&mut self) -> SurfaceTree {
            self.connection.flush().unwrap();
            self.requests.extend(requests_sent(&mut self.server));
            SurfaceTree::replay(
                &self.requests,
                self.compositor,
                self.subcompositor,
                self.parent,
            )
        }
    }

    impl SurfaceTree {
        fn input_region_holds(&self, surface: u32, x: f32, y: f32) -> bool {
            let Some(ops) = self.input_ops.get(&surface) else {
                return true;
            };
            ops.iter()
                .fold(false, |inside, &(add, [left, top, width, height])| {
                    let within = x >= left as f32
                        && x < (left + width) as f32
                        && y >= top as f32
                        && y < (top + height) as f32;
                    if within { add } else { inside }
                })
        }

        fn smithay_surface_at(&self, parent: u32, drawn: &[u32], x: f32, y: f32) -> Option<u32> {
            self.smithay_surface_under(parent, drawn, self.input_region_holds(parent, x, y))
        }

        fn input_stop_right_below(&self, parent: u32, pages: &[u32]) -> bool {
            let [.., below_window, window] = self.stack[..] else {
                return false;
            };
            window == parent
                && !pages.contains(&below_window)
                && self.attached.get(&below_window) == Some(&true)
                && self
                    .input
                    .get(&below_window)
                    .is_some_and(|region| !self.regions_with_area.contains(region))
        }
    }

    #[test]
    fn pointer_lock_raises_only_the_locking_page_above_the_window_and_restores_on_unlock() {
        let mut window = RecordedWindow::with_host(2, None);
        let (page_a, surface_a) = window.pages[0];
        let (page_b, surface_b) = window.pages[1];
        let states = Rc::new(RefCell::new(Vec::new()));
        window.views.set_pointer_lock_changed(Box::new({
            let states = states.clone();
            move |locked| states.borrow_mut().push(locked)
        }));
        window.views.place_pages(vec![
            (page_a, placed_at(page_a, 800)[0].1, Hsla::default()),
            (page_b, placed_at(page_b, 800)[0].1, Hsla::default()),
        ]);
        let before = window.tree();
        assert_eq!(
            before.smithay_surface_under(window.parent, &[surface_a, surface_b], true),
            Some(window.parent)
        );

        window.views.set_pointer_locked(page_a, true);
        let locked = window.tree();
        assert!(window.views.is_pointer_locked());
        assert_eq!(*states.borrow(), vec![true]);
        assert_eq!(
            locked.smithay_surface_under(window.parent, &[surface_a, surface_b], true),
            Some(surface_a)
        );

        window.views.set_pointer_locked(page_b, false);
        assert!(window.views.is_pointer_locked());
        assert_eq!(*states.borrow(), vec![true]);

        window.views.set_pointer_locked(page_a, false);
        let unlocked = window.tree();
        assert!(!window.views.is_pointer_locked());
        assert_eq!(*states.borrow(), vec![true, false]);
        assert_eq!(
            unlocked.smithay_surface_under(window.parent, &[surface_a, surface_b], true),
            Some(window.parent)
        );

        window.views.set_pointer_locked(page_a, true);
        assert!(window.views.is_pointer_locked());
        window.views.detach(page_a);
        assert!(!window.views.is_pointer_locked());
        assert_eq!(*states.borrow(), vec![true, false, true, false]);
    }

    #[test]
    fn a_page_cut_outside_an_interactive_resize_changes_with_the_window() {
        const PAGE_CUT: (u32, u32) = (0, 6);
        let host = Rc::new(RecordingHost::default());
        let mut window = RecordedWindow::with_host(1, Some(host.clone()));
        let (id, page) = window.pages[0];
        window.views.place_pages(placed_at(id, 800));
        window.parent_surface.commit();
        window.views.after_commit();
        window.connection.flush().unwrap();
        let subsurface = requests_sent(&mut window.server)
            .into_iter()
            .find(|(object, opcode, args)| {
                *object == window.subcompositor && *opcode == 1 && args[1] == page
            })
            .unwrap()
            .2[0];
        let surface = window.views.views.borrow()[0].surface.clone();
        *host.cuts.borrow_mut() = Some(surface);

        let start = std::time::Instant::now();
        window.views.hold_pages(&placed_at(id, 700), start);
        window
            .views
            .hold_pages(&placed_at(id, 700), start + RESIZE_WAIT_CAP);
        window.views.place_pages(placed_at(id, 700));
        window.parent_surface.commit();
        window.views.after_commit();
        window.connection.flush().unwrap();
        let order: Vec<(u32, u32)> = requests_sent(&mut window.server)
            .into_iter()
            .filter_map(|(object, opcode, _)| {
                if object == page && opcode == 6 {
                    Some(PAGE_CUT)
                } else if object == subsurface && matches!(opcode, 4 | 5)
                    || object == window.parent && opcode == 6
                {
                    Some((object, opcode))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            order,
            [
                (subsurface, 4),
                PAGE_CUT,
                (window.parent, 6),
                (subsurface, 5)
            ],
            "the cut waits for the window's commit, then the page draws on its own again"
        );
    }

    #[test]
    fn a_page_takes_the_windows_size_before_the_window_shows_it() {
        let host = Rc::new(RecordingHost::default());
        let mut window = RecordedWindow::with_host(1, Some(host.clone()));
        let (id, page) = window.pages[0];
        let surface = window.views.views.borrow()[0].surface.clone();
        *host.cuts.borrow_mut() = Some(surface);
        let (page_sized, window_commit) = ((page, 6), (window.parent, 6));
        for (width, arrives) in [(800, "from another window"), (500, "after it was hidden")] {
            window.views.place_pages(placed_at(id, width));
            window.connection.flush().unwrap();
            let order: Vec<(u32, u32)> = requests_sent(&mut window.server)
                .into_iter()
                .map(|(object, opcode, _)| (object, opcode))
                .filter(|request| [page_sized, window_commit].contains(request))
                .collect();
            assert_eq!(
                order,
                [page_sized, window_commit],
                "a page that arrives {arrives} is cut before it is shown, and told once"
            );
            assert_eq!(host.shown_now.take(), [true]);
            window.parent_surface.commit();
            window.views.after_commit();
            window.views.place_pages(Vec::new());
            window.connection.flush().unwrap();
            requests_sent(&mut window.server);
        }
    }

    #[test]
    fn niri_releases_a_stranded_page_buffer_once_without_polling_a_static_page() {
        let host = Rc::new(RecordingHost::default());
        let mut window = RecordedWindow::with_host(1, Some(host.clone()));
        let (id, page) = window.pages[0];
        window.views.place_pages(placed_at(id, 800));
        window.parent_surface.commit();
        window.views.after_commit();
        let shown = {
            let views = window.views.views.borrow();
            let view = &views[0];
            PlacementShown {
                key: view.key,
                generation: view.generation,
                placement: view.placements_sent,
            }
        };
        window.tree();
        let advance = || {
            let task = host
                .tasks
                .borrow_mut()
                .pop()
                .expect("page progress arms a check");
            assert!(host.tasks.borrow().is_empty());
            task();
        };
        let views = window.views.clone();
        let frame = || views.placement_shown(shown, true);
        frame();
        frame();
        advance();
        window.connection.flush().unwrap();
        let requests = requests_sent(&mut window.server);
        assert_eq!(requests.len(), 2);
        assert!(
            requests
                .iter()
                .all(|(object, op, _)| *object == page && *op == 3)
        );
        advance();
        assert_eq!(
            requests_sent(&mut window.server),
            [(window.parent, 6, vec![])]
        );
        assert!(host.tasks.borrow().is_empty());
        frame();
        window.views.stage_parent_geometry();
        window.tree();
        advance();
        assert!(requests_sent(&mut window.server).is_empty());
        window.parent_surface.commit();
        window.views.after_commit();
        frame();
        window.tree();
        advance();
        assert_eq!(
            requests_sent(&mut window.server),
            [(window.parent, 6, vec![])]
        );
        frame();
        window.views.set_synchronized(true);
        window.tree();
        advance();
        assert!(requests_sent(&mut window.server).is_empty());
        window.views.set_synchronized(false);
        frame();
        let pending = views.views.borrow()[0]
            .niri_watch
            .as_ref()
            .unwrap()
            .pending
            .as_ref()
            .unwrap()
            .0
            .clone();
        assert!(pending.is_alive());
        window.views.place_pages(Vec::new());
        assert!(!pending.is_alive());
        window.views.place_pages(placed_at(id, 800));
        window.tree();
        advance();
        frame();
        window.connection.flush().unwrap();
        assert!(requests_sent(&mut window.server).is_empty());
        assert_eq!(window.views.frame_shown(id), Some(false));
        assert!(host.tasks.borrow().is_empty());
    }

    #[test]
    fn a_page_at_no_opacity_waits_beneath_the_page_it_would_cover() {
        let mut window = RecordedWindow::with_pages(2);
        let [tab, popup] = [0, 1].map(|index| window.pages[index]);
        let (red, green) = (gpui::red(), gpui::green());
        let mut draw = |opacity: f32| {
            let mut scene = Scene::default();
            for (id, bounds, background, opacity) in [
                (tab.0, bounds(0., 40., 1200., 800.), red, 1.),
                (popup.0, bounds(1100., 52., 25., 25.), green, opacity),
            ] {
                let mut view = PaintNativeView::new(
                    id,
                    gpui::HitboxId::placeholder(),
                    bounds,
                    gpui::ContentMask { bounds },
                    background,
                );
                view.opacity = opacity;
                scene.insert_primitive(view);
            }
            scene.finish();
            let placed = window.views.page_placements(&scene);
            assert_eq!(
                placed.len(),
                2,
                "both pages stay mapped so they keep drawing"
            );
            assert_eq!(placed[0].2, red, "the backdrop keeps the tab's color");
            window.views.place_pages(placed);
            let pages: Vec<u32> = window
                .tree()
                .stack
                .into_iter()
                .filter(|surface| [tab.1, popup.1].contains(surface))
                .collect();
            pages
        };
        for _ in 0..2 {
            assert_eq!(
                draw(0.),
                [popup.1, tab.1],
                "the tab covers a popup not shown yet"
            );
            assert_eq!(
                draw(0.1),
                [tab.1, popup.1],
                "a popup that fades in is on top"
            );
            assert_eq!(draw(1.), [tab.1, popup.1]);
        }
    }

    #[test]
    fn stationary_pointer_tracks_the_top_page_at_its_visible_origin() {
        use gpui::{NativeViewInputStep::*, px, size};
        let window = RecordedWindow::with_pages(3);
        let area = Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(900.)));
        let steps = Rc::new(RefCell::new(vec![ToView(area)]));
        window.views.set_page_hit_test(Box::new({
            let steps = steps.clone();
            move |at| super::super::window::input_goes_to_page(Some(&steps.borrow()), at)
        }));
        let keys: Vec<_> = window
            .views
            .views
            .borrow()
            .iter()
            .map(|v| v.key as u64)
            .collect();
        let [source, peek, popup] = [0, 1, 2].map(|i| window.pages[i].0);
        let layer = |id, visible| (id, page(rect(0, 0, 1200, 900), visible), Hsla::default());
        let back = layer(source, rect(40, 20, 1100, 850));
        let card = layer(peek, rect(120, 80, 800, 600));
        let menu = layer(popup, rect(750, 440, 100, 80));
        let hit = || wayland_pointer_target(keys[0], 770.25, 451.5);
        for stack in [
            vec![back],
            vec![back, card],
            vec![back, card, menu],
            vec![back, menu, card],
            vec![back, card],
            vec![back],
        ] {
            let top = stack.last().unwrap().0;
            window.views.place_pages(stack);
            let expected = if top == peek {
                (keys[1], 690.25, 391.5)
            } else if top == popup {
                (keys[2], 60.25, 31.5)
            } else {
                (keys[0], 770.25, 451.5)
            };
            assert_eq!(hit(), Some(expected));
            steps.borrow_mut().push(ToWindow(area));
            assert_eq!(hit(), None);
            steps.borrow_mut().pop();
        }
        window.views.place_pages(vec![back, card]);
        for x in [119.75, 120., 919.75, 920.] {
            for y in [79.75, 80., 679.75, 680.] {
                let target = wayland_pointer_target(keys[0], x - 40., y - 20.).unwrap();
                assert_eq!(
                    target.0 == keys[1],
                    (120.0..920.).contains(&x) && (80.0..680.).contains(&y)
                );
            }
        }
        steps.borrow_mut().push(ScrollThrough(area));
        assert_eq!(hit(), Some((keys[1], 690.25, 391.5)));
        steps.borrow_mut().push(ToWindow(area));
        for (locked, expected) in [
            (source, (keys[0], 770.25, 451.5)),
            (peek, (keys[1], 690.25, 391.5)),
        ] {
            window.views.set_pointer_locked(locked, true);
            assert_eq!(hit(), Some(expected));
            window.views.set_pointer_locked(locked, false);
            assert_eq!(hit(), None);
        }
        steps.borrow_mut().pop();
        window.views.detach(peek);
        assert_eq!(hit(), Some((keys[0], 770.25, 451.5)));
        window.views.place_pages(vec![]);
        assert_eq!(hit(), None);
    }

    #[test]
    fn stationary_pointer_only_changes_focus_on_the_first_button() {
        let window = RecordedWindow::with_pages(1);
        let surface = window.views.views.borrow()[0].surface.id();
        let buttons = gpui::MouseButton::all();
        for held in 0..1 << buttons.len() {
            for (index, button) in buttons.iter().enumerate() {
                for pressed in [true, false] {
                    let mut pointer = PagePointer::entered(&surface, Default::default()).unwrap();
                    for (i, held_button) in buttons.iter().enumerate() {
                        if held & (1 << i) != 0 {
                            pointer.starts_grab(*held_button, true);
                        }
                    }
                    pointer.moved(point(gpui::px(500.), gpui::px(500.)));
                    assert_eq!(pointer.starts_grab(*button, pressed), pressed && held == 0);
                    let free = !pressed && held & !(1 << index) == 0;
                    assert_eq!(pointer.starts_grab(*button, true), free);
                    for other in &buttons {
                        assert!(!pointer.starts_grab(*other, false));
                    }
                    assert!(pointer.starts_grab(*button, true));
                }
            }
        }
    }

    #[test]
    fn a_pointer_over_a_page_keeps_its_latest_place_in_the_window() {
        let window = RecordedWindow::with_pages(2);
        let at = |x: f32, y: f32| gpui::point(gpui::px(x), gpui::px(y));
        assert!(PagePointer::entered(&window.parent_surface.id(), at(5., 6.)).is_none());
        for (index, (id, page)) in window.pages.iter().enumerate() {
            let surface = window.views.views.borrow()[index].surface.id();
            assert_eq!(surface.protocol_id(), *page);
            let mut pointer = PagePointer::entered(&surface, at(5., 6.)).unwrap();
            assert_eq!(pointer.id, *id);
            assert_eq!(
                pointer.window_position(),
                None,
                "a page that isn't placed has no place"
            );
            window.views.place_pages(placed_at(*id, 800));
            let origin = window.views.window_position(*id, at(0., 0.)).unwrap();
            assert_eq!(pointer.window_position(), Some(origin + at(5., 6.)));
            pointer.moved(at(90., 70.));
            let kept = pointer.clone();
            assert_eq!(kept.window_position(), Some(origin + at(90., 70.)));
        }
    }

    #[test]
    fn a_remapped_page_waits_for_its_own_frame_even_after_a_same_size_commit() {
        let host = Rc::new(RecordingHost::default());
        let mut window = RecordedWindow::with_host(2, Some(host.clone()));
        let [(old, red), (new, green)] = window.pages[..] else {
            unreachable!()
        };
        let present = |ids: &[NativeViewId]| {
            window
                .views
                .place_pages(ids.iter().flat_map(|id| placed_at(*id, 800)).collect());
            window.parent_surface.commit();
            window.views.after_commit();
        };
        let pending = |id| {
            let views = window.views.views.borrow();
            let view = views.iter().find(|view| view.id == id).unwrap();
            PlacementShown {
                key: view.key,
                generation: view.generation,
                placement: view.placement_unshown.as_ref().unwrap().0,
            }
        };
        present(&[new]);
        let stale = pending(new);
        let stale_callback = window.views.views.borrow()[1]
            .placement_unshown
            .as_ref()
            .unwrap()
            .1
            .0
            .clone();
        assert!(stale_callback.is_alive());
        present(&[old]);
        assert!(!stale_callback.is_alive());
        assert_eq!(window.views.frame_shown(new), Some(false));
        present(&[old, new]);
        let current = pending(new);
        window.views.note_committed(new, current.placement);
        window.views.placement_shown(stale, false);
        assert_eq!(window.views.frame_shown(new), Some(false));
        window.views.placement_shown(current, false);
        assert!(host.tasks.borrow().is_empty());
        assert_eq!(window.views.frame_shown(new), Some(true));
        assert_eq!(window.views.frame_shown(old), Some(false));
        assert!(
            window
                .tree()
                .stack
                .windows(2)
                .any(|pair| pair == [red, green])
        );
    }

    #[test]
    fn the_input_stop_stays_right_below_the_window_as_pages_map_reorder_hide_and_detach() {
        let mut window = RecordedWindow::with_pages(2);
        let parent = window.parent;
        let [(first, first_page), (second, second_page)] = window.pages[..] else {
            unreachable!()
        };
        let first_placed = placed_at(first, 800).remove(0);
        let second_placed = (
            second,
            page(rect(120, 80, 400, 300), rect(120, 80, 400, 300)),
            Hsla::default(),
        );
        for (step, placed, drawn, top_page) in [
            ("one page", vec![first_placed], vec![first_page], first_page),
            (
                "a second page maps over it",
                vec![first_placed, second_placed],
                vec![first_page, second_page],
                second_page,
            ),
            (
                "the pages swap",
                vec![second_placed, first_placed],
                vec![first_page, second_page],
                first_page,
            ),
        ] {
            window.views.place_pages(placed);
            let tree = window.tree();
            assert!(
                tree.input_stop_right_below(parent, &drawn),
                "{step}: a mapped, input-less stop sits right below the window, above every page"
            );
            assert_eq!(
                tree.smithay_surface_under(parent, &drawn, true),
                Some(parent),
                "{step}: a menu drawn over the pages takes the press on niri"
            );
            assert_eq!(
                tree.smithay_surface_under(parent, &drawn, false),
                Some(top_page),
                "{step}: the topmost page takes a press through its hole"
            );
        }
        window.views.place_pages(Vec::new());
        let tree = window.tree();
        let below_window = tree.stack[tree.stack.len() - 2];
        assert_eq!(
            tree.attached.get(&below_window),
            Some(&false),
            "with no page shown the stop unmaps with the backdrop"
        );
        assert_eq!(tree.smithay_surface_under(parent, &[], true), Some(parent));
        assert_eq!(tree.smithay_surface_under(parent, &[], false), None);
        window.views.detach_all();
        let tree = window.tree();
        assert_eq!(
            tree.stack,
            vec![parent],
            "closing the window destroys the stop with the backdrop and the pages"
        );
    }

    type DrawnPage = (u32, (i32, i32), bool);

    fn pages_kwin_draws_while_a_window_buffer_renders(
        requests: &[(u32, u32, Vec<u32>)],
        subcompositor: u32,
        parent: u32,
        pages: &[u32],
    ) -> Vec<Vec<DrawnPage>> {
        let mut roles: HashMap<u32, u32> = HashMap::new();
        let mut shown = vec![parent];
        let mut staged = vec![parent];
        let mut at: HashMap<u32, (i32, i32)> = HashMap::new();
        let mut staged_at: HashMap<u32, (i32, i32)> = HashMap::new();
        let mut buffer_staged = false;
        let mut frames = Vec::new();
        for (object, opcode, args) in requests {
            if *object == subcompositor && *opcode == 1 {
                roles.insert(args[0], args[1]);
                shown.push(args[1]);
                staged.push(args[1]);
                at.insert(args[1], (0, 0));
            } else if let Some(&surface) = roles.get(object) {
                match opcode {
                    0 => {
                        roles.remove(object);
                        shown.retain(|stacked| *stacked != surface);
                        staged.retain(|stacked| *stacked != surface);
                        at.remove(&surface);
                        staged_at.remove(&surface);
                    }
                    1 => {
                        staged_at.insert(surface, (args[0] as i32, args[1] as i32));
                    }
                    3 => {
                        staged.retain(|stacked| *stacked != surface);
                        let sibling = staged
                            .iter()
                            .position(|stacked| *stacked == args[0])
                            .expect("placed below a surface in the same tree");
                        staged.insert(sibling, surface);
                    }
                    _ => {}
                }
            } else if *object == parent && *opcode == 1 {
                buffer_staged = args[0] != 0;
            } else if *object == parent && *opcode == 6 {
                if std::mem::take(&mut buffer_staged) {
                    let window = shown.iter().position(|stacked| *stacked == parent);
                    frames.push(
                        shown
                            .iter()
                            .enumerate()
                            .filter(|(_, surface)| pages.contains(surface))
                            .map(|(index, surface)| (*surface, at[surface], Some(index) < window))
                            .collect(),
                    );
                }
                shown = staged.clone();
                at.extend(staged_at.drain());
            }
        }
        frames
    }

    #[test]
    fn a_page_mapped_again_is_in_its_slot_under_the_window_before_the_window_buffer_lands_on_kwin()
    {
        let mut window = RecordedWindow::with_pages(2);
        let [(first, first_page), (second, second_page)] = window.pages[..] else {
            unreachable!()
        };
        let frame = window
            .views
            .backdrop_globals
            .as_ref()
            .and_then(|globals| globals.pixel([0; 3], &window.qh))
            .expect("a buffer for the window to commit");
        let switches = [
            (first, first_page),
            (second, second_page),
            (first, first_page),
            (second, second_page),
        ];
        for (shown, _) in switches {
            window.views.place_pages(placed_at(shown, 800));
            window.parent_surface.attach(Some(&frame), 0, 0);
            window.parent_surface.commit();
            window.views.after_commit();
        }
        window.connection.flush().unwrap();
        window.requests.extend(requests_sent(&mut window.server));
        let drawn = pages_kwin_draws_while_a_window_buffer_renders(
            &window.requests,
            window.subcompositor,
            window.parent,
            &[first_page, second_page],
        );
        let in_its_slot: Vec<Vec<DrawnPage>> = switches
            .iter()
            .map(|(_, page)| vec![(*page, (9, 9), true)])
            .collect();
        assert_eq!(
            drawn, in_its_slot,
            "KWin shows a new subsurface at once, over the window at its origin, and holds the \
             window's buffer commit until the GPU has drawn it, so a page has to be placed and \
             stacked by a commit that waits for no buffer"
        );
    }

    #[test]
    fn a_page_arriving_beside_a_finished_resize_leaves_the_resized_buffer_to_the_window_commit() {
        let mut window = RecordedWindow::with_pages(2);
        let [(resized, _), (arriving, _)] = window.pages[..] else {
            unreachable!()
        };
        let parent_commits = |window: &mut RecordedWindow| {
            window.tree();
            window
                .requests
                .iter()
                .filter(|(object, opcode, _)| *object == window.parent && *opcode == 6)
                .count()
        };
        window.views.place_pages(placed_at(resized, 800));
        window.parent_surface.commit();
        window.views.after_commit();
        let split: Vec<_> = placed_at(resized, 400)
            .into_iter()
            .chain(placed_at(arriving, 400))
            .collect();
        window.views.hold_pages(&split, std::time::Instant::now());
        let resize = window.views.views.borrow()[0].placements_sent;
        window.views.note_committed(resized, resize);
        let before = parent_commits(&mut window);
        window.views.place_pages(split);
        assert_eq!(
            parent_commits(&mut window),
            before,
            "a commit before the window's buffer would show the resized page ahead of its chrome"
        );
        window.parent_surface.commit();
        window.views.after_commit();
        window.views.place_pages(placed_at(resized, 400));
        window.parent_surface.commit();
        window.views.after_commit();
        let settled = parent_commits(&mut window);
        window.views.place_pages(
            placed_at(resized, 400)
                .into_iter()
                .chain(placed_at(arriving, 400))
                .collect(),
        );
        assert_eq!(
            parent_commits(&mut window),
            settled + 1,
            "once the resize is presented, an arriving page is placed ahead of the buffer again"
        );
    }

    #[test]
    fn a_pointer_lock_leaves_a_resized_page_to_the_window_commit() {
        let mut window = RecordedWindow::with_pages(1);
        let (page, _) = window.pages[0];
        let parent_commits = |window: &mut RecordedWindow| {
            window.tree();
            window
                .requests
                .iter()
                .filter(|(object, opcode, _)| *object == window.parent && *opcode == 6)
                .count()
        };
        window.views.place_pages(placed_at(page, 800));
        window.parent_surface.commit();
        window.views.after_commit();
        window
            .views
            .hold_pages(&placed_at(page, 400), std::time::Instant::now());
        let held = parent_commits(&mut window);
        window.views.set_pointer_locked(page, true);
        assert_eq!(
            parent_commits(&mut window),
            held + 1,
            "the page hasn't drawn its new size, so the lock is ready at once"
        );
        let resize = window.views.views.borrow()[0].placements_sent;
        window.views.note_committed(page, resize);
        window.views.set_pointer_locked(page, false);
        assert_eq!(
            parent_commits(&mut window),
            held + 1,
            "a commit now would show the page's new size without the window's frame"
        );
        window.views.place_pages(placed_at(page, 400));
        window.parent_surface.commit();
        window.views.after_commit();
        let presented = parent_commits(&mut window);
        window.views.set_pointer_locked(page, true);
        assert_eq!(parent_commits(&mut window), presented + 1);
    }

    const PEEK_WINDOW: [f32; 2] = [800., 600.];
    const PEEK_INSET: f32 = 9.;
    const PEEK_WIDTH: f32 = 190.;
    const PEEK_TRAVEL: f32 = PEEK_WIDTH + 12.;
    const PEEK_FRAMES: u32 = 9;

    struct SidebarPeekingOverPage {
        page: Option<gpui::NativeView>,
        sidebar_left: f32,
        sidebar_hitbox: bool,
    }

    impl gpui::Render for SidebarPeekingOverPage {
        fn render(
            &mut self,
            window: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            use gpui::prelude::FluentBuilder as _;
            use gpui::{InteractiveElement as _, ParentElement as _, Styled as _, px};
            let page = self.page.get_or_insert_with(|| {
                unsafe { gpui::NativeView::new(std::ptr::NonNull::dangling(), window, cx) }
                    .expect("the test platform attaches native views")
            });
            let [width, height] = PEEK_WINDOW;
            gpui::div()
                .w(px(width))
                .h(px(height))
                .relative()
                .child(
                    gpui::div()
                        .absolute()
                        .left(px(PEEK_INSET))
                        .top(px(PEEK_INSET))
                        .w(px(width - 2. * PEEK_INSET))
                        .h(px(height - 2. * PEEK_INSET))
                        .child(page.clone()),
                )
                .child(
                    gpui::div()
                        .id("peek-sidebar")
                        .absolute()
                        .left(px(self.sidebar_left))
                        .top(px(PEEK_INSET))
                        .w(px(PEEK_WIDTH))
                        .h(px(height - 2. * PEEK_INSET))
                        .rounded(px(7.))
                        .when(self.sidebar_hitbox, |this| this.occlude()),
                )
        }
    }

    fn sidebar_left_at(trailing: bool, frame: u32) -> f32 {
        let hidden = 1. - frame as f32 / PEEK_FRAMES as f32;
        if trailing {
            PEEK_WINDOW[0] - PEEK_INSET - PEEK_WIDTH + hidden * PEEK_TRAVEL
        } else {
            PEEK_INSET - hidden * PEEK_TRAVEL
        }
    }

    struct PeekSample {
        case: String,
        part: &'static str,
        at: [f32; 2],
        on_sidebar: bool,
        over_page: bool,
        under: Option<u32>,
        under_without_stop: Option<u32>,
    }

    fn surface_under_a_peeking_sidebar(
        cx: &mut gpui::TestAppContext,
        trailing: bool,
        sidebar_hitbox: bool,
    ) -> (u32, u32, Vec<PeekSample>) {
        use gpui::AppContext as _;
        let mut recorded = RecordedWindow::with_pages(1);
        let parent = recorded.parent;
        let [(page_id, page_surface)] = recorded.pages[..] else {
            unreachable!()
        };
        let [width, height] = PEEK_WINDOW;
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|_| SidebarPeekingOverPage {
                    page: None,
                    sidebar_left: sidebar_left_at(trailing, 0),
                    sidebar_hitbox,
                })
            })
            .unwrap()
        });
        let page_frame = rect(
            PEEK_INSET as i32,
            PEEK_INSET as i32,
            (width - 2. * PEEK_INSET) as i32,
            (height - 2. * PEEK_INSET) as i32,
        );
        let over_page = |[x, y]: [f32; 2]| {
            x >= PEEK_INSET && x < width - PEEK_INSET && y >= PEEK_INSET && y < height - PEEK_INSET
        };
        let side = if trailing { "right" } else { "left" };
        let mut samples = Vec::new();
        for frame in 1..=PEEK_FRAMES {
            let left = sidebar_left_at(trailing, frame);
            window
                .update(cx, |view, _, cx| {
                    view.sidebar_left = left;
                    cx.notify();
                })
                .unwrap();
            let steps = cx
                .update(|cx| {
                    cx.update_window(window.into(), |_, window, cx| {
                        window.draw(cx);
                        window.native_view_input_steps_for_test()
                    })
                })
                .unwrap();
            crate::linux::wayland::window::apply_input_region(
                &recorded.parent_surface,
                &recorded.compositor_proxy,
                &recorded.qh,
                Some(&steps),
            );
            recorded.views.place_pages(vec![(
                page_id,
                page(page_frame, page_frame),
                Hsla::default(),
            )]);
            let tree = recorded.tree();
            assert!(
                tree.input_stop_right_below(parent, &[page_surface]),
                "{side} sidebar, slide frame {frame}: the input stop sits right below the window"
            );
            let mut without_stop = tree.clone();
            let stop = without_stop.stack[without_stop.stack.len() - 2];
            without_stop.stack.retain(|surface| *surface != stop);
            let shown_left = left.max(0.);
            let shown_right = (left + PEEK_WIDTH).min(width);
            let (top, bottom) = (PEEK_INSET, height - PEEK_INSET);
            let middle = (top + bottom) / 2.;
            let mut points = Vec::new();
            if shown_right - shown_left >= 1. {
                let centre = (shown_left + shown_right) / 2.;
                points.extend([
                    ("header", [centre, top + 12.], true),
                    ("tab rows", [centre, top + 120.], true),
                    ("dead space", [centre, middle], true),
                    ("footer", [centre, bottom - 12.], true),
                    ("top corner", [shown_left + 0.5, top + 0.5], true),
                    ("bottom corner", [shown_right - 0.5, bottom - 0.5], true),
                ]);
                let far = if trailing {
                    shown_left + 0.5
                } else {
                    shown_right - 0.5
                };
                let mut x = if trailing { width - 0.5 } else { 0.5 };
                while if trailing { x >= far } else { x <= far } {
                    points.push(("path in from the window edge", [x, middle], true));
                    x += if trailing { -2. } else { 2. };
                }
            }
            let past = if trailing {
                shown_left - 60.
            } else {
                shown_right + 60.
            };
            points.push(("page beside the sidebar", [past, middle], false));
            for (part, [x, y], on_sidebar) in points {
                samples.push(PeekSample {
                    case: format!("{side} sidebar, slide frame {frame}"),
                    part,
                    at: [x, y],
                    on_sidebar,
                    over_page: over_page([x, y]),
                    under: tree.smithay_surface_at(parent, &[page_surface], x, y),
                    under_without_stop: without_stop.smithay_surface_at(
                        parent,
                        &[page_surface],
                        x,
                        y,
                    ),
                });
            }
        }
        (parent, page_surface, samples)
    }

    #[gpui::test]
    fn a_sidebar_peeking_over_a_page_keeps_the_pointer_from_the_edge_in_on_niri(
        cx: &mut gpui::TestAppContext,
    ) {
        for trailing in [false, true] {
            let (parent, page, samples) = surface_under_a_peeking_sidebar(cx, trailing, true);
            assert!(
                samples
                    .iter()
                    .any(|sample| sample.on_sidebar && sample.over_page)
            );
            for sample in samples {
                let PeekSample { case, part, at, .. } = &sample;
                let expected = if sample.on_sidebar { parent } else { page };
                assert_eq!(
                    sample.under,
                    Some(expected),
                    "{case}: smithay gives the pointer at the {part} {at:?} to the wrong \
                     surface; a page taking it sends the window wl_pointer.leave and the \
                     peeked sidebar hides"
                );
                if sample.on_sidebar && sample.over_page {
                    assert_eq!(
                        sample.under_without_stop,
                        Some(page),
                        "{case}: without the input stop the walk falls through to the page at \
                         the {part} {at:?}, the #8098 bug the stop prevents"
                    );
                }
            }
        }
    }

    #[gpui::test]
    fn without_its_hitbox_a_peeking_sidebar_loses_the_pointer_to_the_page(
        cx: &mut gpui::TestAppContext,
    ) {
        for trailing in [false, true] {
            let (parent, page, samples) = surface_under_a_peeking_sidebar(cx, trailing, false);
            assert!(
                samples
                    .iter()
                    .any(|sample| sample.on_sidebar && sample.over_page)
            );
            for sample in samples.iter().filter(|sample| sample.on_sidebar) {
                let PeekSample { case, part, at, .. } = sample;
                let expected = if sample.over_page { page } else { parent };
                assert_eq!(
                    sample.under,
                    Some(expected),
                    "{case}: the walk reads the input region, so a sidebar the region leaves \
                     out gives its {part} {at:?} to whatever lies under it"
                );
            }
        }
    }

    #[test]
    fn without_single_pixel_buffers_the_backdrop_is_one_opaque_shm_pixel_in_the_same_colour() {
        assert_eq!(
            shm_pixel(backdrop_rgb(gpui::Hsla::from(gpui::Rgba {
                r: 1.,
                g: 0.5,
                b: 0.,
                a: 1.
            }))),
            [0, 128, 255, 255]
        );
        assert_eq!(shm_pixel(backdrop_rgb(gpui::transparent_black())), [255; 4]);
        let fd = shm_file(&[1, 2, 3, 4]).expect("a memfd");
        let mut read = Vec::new();
        let mut file = std::fs::File::from(fd);
        std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(0)).unwrap();
        std::io::Read::read_to_end(&mut file, &mut read).unwrap();
        assert_eq!(read, [1, 2, 3, 4]);
    }

    #[test]
    fn the_backdrop_spans_every_shown_page_in_its_background_or_white() {
        assert_eq!(backdrop_area(std::iter::empty()), None);
        assert_eq!(
            backdrop_area([rect(0, 40, 300, 560), rect(320, 0, 480, 600)].into_iter()),
            Some(rect(0, 0, 800, 600))
        );
        assert_eq!(
            backdrop_rgb(gpui::black()),
            [0, 0, 0],
            "a dark page keeps a dark backdrop"
        );
        assert_eq!(backdrop_rgb(gpui::transparent_black()), [u32::MAX; 3]);
    }

    #[test]
    fn a_page_is_never_a_pixel_off_what_the_compositor_makes_of_its_edges() {
        for scale in [4. / 3., 1.2, 1.25, 1.4, 1.5, 1.6, 1.75, 1.8, 2.25, 2.5] {
            for (x, width) in (0..120).flat_map(|x| (300..420).map(move |width| (x, width))) {
                for spare in [0, 3, 8] {
                    if x < super::SPARE && spare < super::SPARE {
                        continue;
                    }
                    let frame = rect(x, 40, width, 400);
                    let window = rect(0, 0, x + width + spare, 440 + spare);
                    let page = NativeViewFrame {
                        scale,
                        ..page(frame, frame)
                    };
                    let placed = super::on_whole_pixels(&[page], 0, Some(window), false);
                    let edge = |logical: i32| (logical as f32 * scale).round() as i32;
                    assert_eq!(
                        edge(placed.visible.right()) - edge(placed.visible.left()),
                        edge(placed.frame.size.width),
                        "{width} wide at {x}, scale {scale}: a buffer of another size is resampled"
                    );
                    assert_eq!(placed.visible, placed.frame);
                    assert_eq!(placed.frame.intersect(&window), placed.frame);
                    assert_eq!(placed.frame.intersect(&frame), frame, "no gap opens");
                    assert!(placed.frame.size.width - width <= super::SPARE);
                }
            }
        }
        for steps in [132, 138, 156, 204] {
            let scale = steps as f32 / 120.;
            for (x, width) in (0..120).flat_map(|x| (300..420).map(move |width| (x, width))) {
                let frame = rect(x, 40, width, 400);
                let page = NativeViewFrame {
                    scale,
                    ..page(frame, frame)
                };
                let window = Some(rect(0, 0, 800, 800));
                let placed = super::on_whole_pixels(&[page], 0, window, false).frame;
                let edge = |logical: i32| (logical * steps + 60).div_euclid(120);
                assert!(
                    placed.size.width == width
                        || edge(placed.right()) - edge(placed.left()) == edge(placed.size.width),
                    "{width} wide at {x}, scale {scale}: grew to a size that is resampled"
                );
            }
        }
        assert_eq!(super::grown_to_whole_pixels(304, 1.1), 304);
        assert_eq!(super::grown_to_whole_pixels(306, 1.1), 310);
        for scale in [1., 2., 3., 0., -1., f32::NAN, f32::INFINITY] {
            assert_eq!(super::grown_to_whole_pixels(801, scale), 801, "{scale}");
        }
    }

    #[test]
    fn a_page_grows_only_where_the_window_covers_it_and_keeps_its_size_while_it_slides() {
        let at = |frame, visible| NativeViewFrame {
            scale: 1.25,
            ..page(frame, visible)
        };
        let whole = rect(200, 50, 622, 461);
        let framed = rect(0, 0, 830, 519);
        let edge_to_edge = rect(0, 0, 822, 511);
        for (window, resizing, resting) in [
            (framed, false, rect(200, 50, 624, 464)),
            (framed, true, rect(200, 50, 624, 464)),
            (edge_to_edge, false, rect(198, 47, 624, 464)),
            (edge_to_edge, true, whole),
            (whole, false, whole),
        ] {
            let window = Some(window);
            let placed = super::on_whole_pixels(&[at(whole, whole)], 0, window, resizing);
            assert_eq!((placed.frame, placed.visible), (resting, resting));
            for moved in [4, 200, 621] {
                let frame = rect(200 + moved, 50, 622, 461);
                let shown = rect(200 + moved, 50, 622 - moved, 461);
                let sliding = super::on_whole_pixels(&[at(frame, shown)], 0, window, resizing);
                if resting != whole {
                    assert_eq!(sliding.frame.size, resting.size, "moved by {moved}");
                }
                assert!(sliding.visible.right() <= window.unwrap().right());
            }
        }
        let window = Some(rect(0, 0, 1400, 700));
        let beside = rect(822, 50, 400, 464);
        let docked = [at(whole, whole), at(beside, beside)];
        let docked = super::on_whole_pixels(&docked, 0, window, false);
        assert_eq!(docked.visible, rect(198, 50, 624, 464));
        let popup = rect(300, 100, 301, 201);
        let stacked = [at(whole, whole), at(popup, popup)];
        assert_eq!(
            super::on_whole_pixels(&stacked, 1, window, false),
            stacked[1]
        );
        let beneath = super::on_whole_pixels(&stacked, 0, window, false);
        assert_eq!(beneath.visible, rect(200, 50, 624, 464));
    }

    #[test]
    fn edges_round_once_so_a_fractional_scale_never_opens_a_gap() {
        let left = logical_rect(bounds(0.0, 0.0, 301.0, 10.0), 1.25).unwrap();
        let right = logical_rect(bounds(301.0, 0.0, 300.0, 10.0), 1.25).unwrap();
        assert_eq!(left.origin.x + left.size.width, right.origin.x);
        assert_eq!(
            logical_rect(bounds(0.0, 0.0, 10.0, 10.0), 0.0)
                .unwrap()
                .size
                .width,
            10
        );
        assert!(logical_rect(bounds(f32::NAN, 0.0, 10.0, 10.0), 1.0).is_none());
    }

    #[test]
    fn held_resting_offset_keeps_logical_width_stable_across_fractional_shifts() {
        let run = |x, w, mx, mw, shift, sc| {
            let (id, hb) = (NativeViewId::for_test(1), gpui::HitboxId::placeholder());
            let bounds_m = bounds(mx, 0., mw, 600.);
            let mask = gpui::ContentMask { bounds: bounds_m };
            let mut nv =
                PaintNativeView::new(id, hb, bounds(x, 0., w, 600.), mask, Hsla::default());
            nv.resting_offset = point(ScaledPixels(shift), ScaledPixels(0.));
            nv.round_visible_clip = mw < w;
            super::native_view_frame(&nv, sc).unwrap()
        };
        let ok = |f: NativeViewFrame, w: i32| {
            let (fl, vl) = (f.frame.origin.x, f.visible.origin.x);
            f.frame.size.width == w && fl <= vl && vl + f.visible.size.width <= fl + w
        };
        let settled = run(1031., 1003., 1031., 1003., 0., 1.5);
        assert_eq!(settled.frame, rect(687, 0, 669, 400));
        assert_eq!(run(778., 1003., 778., 752., 0., 1.5).frame.size.width, 668);
        for x in [801., 778., 764., 757., 778., 801.] {
            let f = run(x, 1003., x, x - 26., 1031. - x, 1.5);
            assert!(ok(f, 669) && f.frame.origin.x == f.visible.origin.x);
        }
        let w0 = run(1030., 1003., 1030., 1003., 0., 1.5).frame.size.width;
        assert_eq!(w0, 668);
        for (x, mx, mw) in [
            (778., 778., 752.),
            (1029., 1029., 1002.),
            (1028., 1029., 1002.),
        ] {
            assert!(ok(run(x, 1003., mx, mw, 1030. - x, 1.5), 668));
        }
        let vs = [
            (1.75, 1., 52., 6., 51.),
            (2.0, 1., 51., 0., 51.),
            (3.0, 2., 50., 1., 49.),
        ];
        for (sc, vx, vw, mx, mw) in vs {
            let want = run(vx, vw, vx, vw, 0., sc).frame.size.width;
            assert!(ok(run(mx, vw, mx, mw, vx - mx, sc), want));
        }
    }
}

#[cfg(test)]
mod hole_tests {
    use gpui::{
        AppContext as _, Corners, InteractiveElement as _, IntoElement, NativeView,
        ParentElement as _, PlatformHeadlessRenderer as _, Render, Styled as _, TestAppContext,
        Window, div, prelude::FluentBuilder as _, px, rgb,
    };
    use gpui_wgpu::{NativeViewHoles, WgpuHeadlessRenderer};
    use std::ptr::NonNull;

    const SIDE: f32 = 96.;
    const FRAME: f32 = 16.;
    const RADIUS: f32 = 12.;

    struct PageUnderMenu {
        page: Option<NativeView>,
        rounds_hole: bool,
        scroll_through_catcher: bool,
    }

    impl Render for PageUnderMenu {
        fn render(
            &mut self,
            window: &mut Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let page = self.page.get_or_insert_with(|| {
                unsafe { NativeView::new(NonNull::dangling(), window, cx) }
                    .expect("the test platform attaches native views")
            });
            if self.rounds_hole {
                window.set_native_view_corner_radius(page, Corners::all(px(RADIUS)));
            }
            div()
                .size(px(SIDE))
                .bg(rgb(0x0000ff))
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(FRAME))
                        .top(px(FRAME))
                        .size(px(SIDE - 2. * FRAME))
                        .rounded(px(RADIUS))
                        .overflow_hidden()
                        .bg(rgb(0x00ff00))
                        .child(page.clone()),
                )
                .when(self.scroll_through_catcher, |this| {
                    this.child(
                        div()
                            .id("catcher")
                            .absolute()
                            .inset_0()
                            .block_mouse_except_scroll(),
                    )
                })
                .child(
                    div()
                        .id("menu")
                        .on_mouse_down(gpui::MouseButton::Left, |_, _, _| {})
                        .absolute()
                        .left(px(4.))
                        .top(px(40.))
                        .w(px(40.))
                        .h(px(16.))
                        .bg(rgb(0xff0000)),
                )
        }
    }

    fn render(cx: &mut TestAppContext, rounds_hole: bool, holes: bool) -> image::RgbaImage {
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|_| PageUnderMenu {
                    page: None,
                    rounds_hole,
                    scroll_through_catcher: false,
                })
            })
            .unwrap()
        });
        let mut renderer = WgpuHeadlessRenderer::new().expect("the hole test needs WGPU");
        window
            .update(cx, |_, window, cx| {
                window.draw(cx);
                window.draw(cx);
                let scene = window.painted_scene();
                let scale = window.scale_factor();
                renderer.set_native_view_holes(holes.then(|| NativeViewHoles {
                    scale,
                    shown: scene.attached_native_views().map(|view| view.id).collect(),
                }));
                let side = (SIDE * scale) as i32;
                let extent = gpui::size(gpui::DevicePixels(side), gpui::DevicePixels(side));
                renderer.render_scene_to_image(scene, extent).unwrap()
            })
            .unwrap()
    }

    fn at(image: &image::RgbaImage, x: f32, y: f32) -> [u8; 4] {
        let scale = image.width() as f32 / SIDE;
        image.get_pixel((x * scale) as u32, (y * scale) as u32).0
    }

    #[gpui::test]
    fn a_page_shows_through_its_rounded_frame_under_the_menu_drawn_over_it(
        cx: &mut TestAppContext,
    ) {
        for rounds_hole in [false, true] {
            let image = render(cx, rounds_hole, true);
            let case = format!("rounds_hole {rounds_hole}");
            assert_eq!(at(&image, 60., 60.)[3], 0, "{case}: the page shows");
            assert_eq!(
                at(&image, 30., 48.),
                [255, 0, 0, 255],
                "{case}: the menu stays over the page"
            );
            assert_eq!(
                at(&image, 8., 48.),
                [255, 0, 0, 255],
                "{case}: the menu stays beside the page"
            );
            assert_eq!(
                at(&image, 8., 8.),
                [0, 0, 255, 255],
                "{case}: the window outside the frame stays"
            );
            for (x, y) in [
                (FRAME + 1., FRAME + 1.),
                (SIDE - FRAME - 1.5, FRAME + 1.),
                (FRAME + 1., SIDE - FRAME - 1.5),
                (SIDE - FRAME - 1.5, SIDE - FRAME - 1.5),
            ] {
                assert_eq!(
                    at(&image, x, y)[3],
                    255,
                    "{case}: the frame's rounded corner at ({x}, {y}) covers the page"
                );
            }
        }
    }

    #[test]
    fn at_a_fractional_scale_the_hole_erases_only_pixels_the_placed_page_covers() {
        let scale = 1.5;
        let device = |logical: f32| gpui::ScaledPixels(logical * scale);
        let frame = gpui::Bounds {
            origin: gpui::point(device(4.), device(9.)),
            size: gpui::size(device(40.), device(31.)),
        };
        let mut scene = gpui::Scene::default();
        let background = gpui::Bounds {
            origin: gpui::point(gpui::ScaledPixels(0.), gpui::ScaledPixels(0.)),
            size: gpui::size(device(64.), device(64.)),
        };
        scene.insert_primitive(gpui::Quad {
            bounds: background,
            content_mask: gpui::ContentMask { bounds: background },
            background: gpui::rgb(0x0000ff).into(),
            ..Default::default()
        });
        let page = gpui::PaintNativeView::new(
            gpui::NativeViewId::for_test(1),
            gpui::HitboxId::placeholder(),
            frame,
            gpui::ContentMask { bounds: frame },
            gpui::transparent_black(),
        );
        scene.insert_primitive(page);
        scene.finish();
        let mut renderer = WgpuHeadlessRenderer::new().expect("the hole test needs WGPU");
        renderer.set_native_view_holes(Some(NativeViewHoles {
            scale,
            shown: vec![page.id],
        }));
        let side = (64. * scale) as i32;
        let image = renderer
            .render_scene_to_image(
                &scene,
                gpui::size(gpui::DevicePixels(side), gpui::DevicePixels(side)),
            )
            .unwrap();
        let erased_rows: Vec<u32> = (0..image.height())
            .filter(|&y| image.get_pixel(30, y).0[3] == 0)
            .collect();
        assert_eq!(
            erased_rows,
            (14..60).collect::<Vec<_>>(),
            "the page placed at logical 9..40 covers device rows 13.5..60; only whole rows are erased"
        );
        let erased_columns: Vec<u32> = (0..image.width())
            .filter(|&x| image.get_pixel(x, 30).0[3] == 0)
            .collect();
        assert_eq!(erased_columns, (6..66).collect::<Vec<_>>());
        let (s, sc2) = (gpui::ScaledPixels, 1.75_f32);
        let bx = |x, y, w, h| gpui::Bounds::new(gpui::point(s(x), s(y)), gpui::size(s(w), s(h)));
        let (mut p2, mut sc_s) = (page, gpui::Scene::default());
        p2.bounds = bx(6., 14., 52., 49.);
        p2.content_mask.bounds = bx(6., 14., 51., 49.);
        (p2.resting_offset, p2.round_visible_clip) = (gpui::point(s(-5.), s(0.)), true);
        let pl = super::native_view_frame(&p2, sc2).unwrap();
        assert_eq!((pl.frame.size.width, pl.visible.size.width), (29, 29));
        let mut q = gpui::Quad::default();
        (q.bounds, q.content_mask.bounds) = (background, background);
        q.background = gpui::rgb(0x0000ff).into();
        sc_s.insert_primitive(q);
        sc_s.insert_primitive(p2);
        sc_s.finish();
        let (scale, shown) = (sc2, vec![p2.id]);
        renderer.set_native_view_holes(Some(NativeViewHoles { scale, shown }));
        let sz = gpui::size(gpui::DevicePixels(side), gpui::DevicePixels(side));
        let img = renderer.render_scene_to_image(&sc_s, sz).unwrap();
        let cols: Vec<_> = (0..img.width())
            .filter(|&x| img.get_pixel(x, 30).0[3] == 0)
            .collect();
        let lo = (pl.visible.origin.x as f32 * sc2).ceil() as u32;
        let hi = ((pl.visible.origin.x + pl.visible.size.width) as f32 * sc2).floor() as u32;
        assert_eq!(cols, (lo..hi).collect::<Vec<_>>());
    }

    #[gpui::test]
    fn input_reaches_the_page_only_where_it_shows_through_its_rounded_frame(
        cx: &mut TestAppContext,
    ) {
        for (rounds_hole, scroll_through_catcher) in [(false, false), (true, false), (false, true)]
        {
            let window = cx.update(|cx| {
                cx.open_window(Default::default(), |_, cx| {
                    cx.new(|_| PageUnderMenu {
                        page: None,
                        rounds_hole,
                        scroll_through_catcher,
                    })
                })
                .unwrap()
            });
            window
                .update(cx, |_, window, cx| {
                    window.draw(cx);
                    window.draw(cx);
                    let case = format!(
                        "rounds_hole {rounds_hole}, scroll-through catcher {scroll_through_catcher}"
                    );
                    let takes = |x: f32, y: f32| {
                        window.native_view_input_region_takes(gpui::point(px(x), px(y)))
                    };
                    assert!(takes(60., 60.), "{case}: the page takes input where it shows");
                    let steps = window.native_view_input_steps_for_test();
                    let caught = |x: f32, y: f32| {
                        crate::linux::wayland::window::catches_page_click(
                            Some(&steps),
                            gpui::point(px(x), px(y)),
                        )
                    };
                    assert_eq!(
                        caught(60., 60.),
                        scroll_through_catcher,
                        "{case}: a click on the page under an outside-click catcher also reaches the catcher"
                    );
                    assert!(!caught(8., 8.), "{case}: only clicks over the page are passed on");
                    assert!(!takes(30., 48.), "{case}: the menu over the page keeps its input");
                    assert!(!takes(8., 8.), "{case}: the window outside the frame keeps its input");
                    for (x, y) in [
                        (FRAME + 1., FRAME + 1.),
                        (SIDE - FRAME - 1.5, FRAME + 1.),
                        (FRAME + 1., SIDE - FRAME - 1.5),
                        (SIDE - FRAME - 1.5, SIDE - FRAME - 1.5),
                    ] {
                        assert!(
                            !takes(x, y),
                            "{case}: the frame's rounded corner at ({x}, {y}) keeps its input"
                        );
                    }
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn a_window_that_hosts_no_page_holes_erases_nothing(cx: &mut TestAppContext) {
        let image = render(cx, true, false);
        assert_eq!(at(&image, 60., 60.), [0, 255, 0, 255]);
    }
}
