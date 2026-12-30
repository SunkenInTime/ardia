#[cfg(test)]
use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use ::platform::{
    CallerApp, FrameOpError, HostCapabilities, HostWindowHandle, LogicalRect, WindowGeometry,
    WindowRole,
};
use state::{BrowserState, WindowId};

use crate::coordinator::AppCoordinator;

pub(crate) use crate::platform::host_window as backend;
#[cfg(any(windows, test))]
pub(crate) mod windows_frame;

#[cfg(test)]
pub(crate) use crate::platform::window_corners::linux_corner_sample;
#[cfg(test)]
pub(crate) mod conformance;
#[cfg(test)]
pub mod fake;

pub const MAX_FRAME_COORDINATE: f64 = 100_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CornerSample {
    pub window: HostWindowHandle,
    pub square_now: bool,
    pub radius: Option<f64>,
    pub windowed_radius: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyWindowOcclusion {
    pub page_occluded: bool,
    pub shown_on_screen: bool,
}

pub trait HostWindowBridge: Send + Sync {
    fn capabilities(&self) -> HostCapabilities;

    fn native_handle(
        &self,
        coordinator: &AppCoordinator,
        window: &WindowId,
    ) -> Option<HostWindowHandle>;

    fn geometry(&self, coordinator: &AppCoordinator, window: &WindowId) -> Option<WindowGeometry>;

    fn is_visible(&self, coordinator: &AppCoordinator, window: &WindowId) -> bool;

    fn is_shown_on_screen(&self, coordinator: &AppCoordinator, window: &WindowId) -> bool;

    fn set_frame(
        &self,
        coordinator: &AppCoordinator,
        window: &WindowId,
        frame: LogicalRect,
    ) -> Result<WindowGeometry, FrameOpError>;

    fn set_zoomed(
        &self,
        coordinator: &AppCoordinator,
        window: &WindowId,
        on: bool,
    ) -> Result<WindowGeometry, FrameOpError>;

    fn is_key_window(&self, coordinator: &AppCoordinator, window: &WindowId) -> Option<bool>;

    fn behind_an_engine_window(&self, coordinator: &AppCoordinator, window: &WindowId) -> bool;

    fn key_window_occlusion(&self) -> Option<KeyWindowOcclusion>;

    fn set_window_role(&self, handle: HostWindowHandle, role: WindowRole);

    fn set_window_accessibility_title(&self, handle: HostWindowHandle);

    fn accessibility_title(&self, handle: HostWindowHandle) -> Option<String>;

    fn accessibility_subrole(&self, handle: HostWindowHandle) -> Option<String>;

    fn caller_app_for_link(&self, sent_by: Option<&str>) -> Option<CallerApp>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NativeHostWindowBridge;

impl HostWindowBridge for NativeHostWindowBridge {
    fn capabilities(&self) -> HostCapabilities {
        backend::capabilities()
    }

    fn native_handle(
        &self,
        coordinator: &AppCoordinator,
        window: &WindowId,
    ) -> Option<HostWindowHandle> {
        backend::native_handle(coordinator, window)
    }

    fn geometry(&self, coordinator: &AppCoordinator, window: &WindowId) -> Option<WindowGeometry> {
        backend::geometry(coordinator, window)
    }

    fn is_visible(&self, coordinator: &AppCoordinator, window: &WindowId) -> bool {
        backend::is_visible(coordinator, window)
    }

    fn is_shown_on_screen(&self, coordinator: &AppCoordinator, window: &WindowId) -> bool {
        backend::is_shown_on_screen(coordinator, window)
    }

    fn set_frame(
        &self,
        coordinator: &AppCoordinator,
        window: &WindowId,
        frame: LogicalRect,
    ) -> Result<WindowGeometry, FrameOpError> {
        backend::set_frame(coordinator, window, frame)
    }

    fn set_zoomed(
        &self,
        coordinator: &AppCoordinator,
        window: &WindowId,
        on: bool,
    ) -> Result<WindowGeometry, FrameOpError> {
        backend::set_zoomed(coordinator, window, on)
    }

    fn is_key_window(&self, coordinator: &AppCoordinator, window: &WindowId) -> Option<bool> {
        backend::is_key_window(coordinator, window)
    }

    fn behind_an_engine_window(&self, coordinator: &AppCoordinator, window: &WindowId) -> bool {
        backend::behind_an_engine_window(coordinator, window)
    }

    fn key_window_occlusion(&self) -> Option<KeyWindowOcclusion> {
        backend::key_window_occlusion()
    }

    fn set_window_role(&self, handle: HostWindowHandle, role: WindowRole) {
        backend::set_window_role(handle, role);
    }

    fn set_window_accessibility_title(&self, handle: HostWindowHandle) {
        backend::set_window_accessibility_title(handle);
    }

    fn accessibility_title(&self, handle: HostWindowHandle) -> Option<String> {
        backend::accessibility_title(handle)
    }

    fn accessibility_subrole(&self, handle: HostWindowHandle) -> Option<String> {
        backend::accessibility_subrole(handle)
    }

    fn caller_app_for_link(&self, sent_by: Option<&str>) -> Option<CallerApp> {
        backend::caller_app_for_link(sent_by)
    }
}

impl AppCoordinator {
    pub fn gpui_window(&self, window: &WindowId) -> Option<gpui::AnyWindowHandle> {
        self.bridge.lock().gpui.get(window).copied()
    }

    pub(crate) fn register_app_window(&self, window: &WindowId, handle: Option<HostWindowHandle>) {
        let mut bridge = self.bridge.lock();
        match handle {
            Some(handle) if handle.is_valid() => {
                bridge.app_windows.insert(window.clone(), handle);
            }
            _ => {
                bridge.app_windows.remove(window);
            }
        }
    }

    pub(crate) fn unregister_gpui_bridge(&self, window: &WindowId) -> bool {
        let mut bridge = self.bridge.lock();
        bridge.app_windows.remove(window);
        bridge.gpui_geometry.remove(window);
        let removed = bridge.gpui.remove(window).is_some();
        bridge.mirror_escape_facts(window);
        removed
    }

    #[cfg(test)]
    pub(crate) fn unregister_app_window(&self, window: &WindowId) {
        self.bridge.lock().app_windows.remove(window);
    }
}

#[cfg(test)]
thread_local! {
    static TEST_BRIDGE: RefCell<Option<Arc<dyn HostWindowBridge>>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub struct TestBridgeGuard {
    previous: Option<Arc<dyn HostWindowBridge>>,
}

#[cfg(test)]
impl Drop for TestBridgeGuard {
    fn drop(&mut self) {
        let previous = self.previous.take();
        let _ = TEST_BRIDGE.try_with(|slot| {
            *slot.borrow_mut() = previous;
        });
    }
}

#[cfg(test)]
pub fn install_test_bridge(bridge: Arc<dyn HostWindowBridge>) -> TestBridgeGuard {
    let previous = TEST_BRIDGE.with(|slot| slot.borrow_mut().replace(bridge));
    TestBridgeGuard { previous }
}

fn with_bridge<T>(body: impl FnOnce(&dyn HostWindowBridge) -> T) -> T {
    #[cfg(test)]
    {
        let installed = TEST_BRIDGE.with(|slot| slot.borrow().clone());
        if let Some(bridge) = installed {
            return body(&*bridge);
        }
    }
    body(&NativeHostWindowBridge)
}

pub fn capabilities() -> HostCapabilities {
    with_bridge(|bridge| bridge.capabilities())
}

pub fn native_handle(coordinator: &AppCoordinator, window: &WindowId) -> Option<HostWindowHandle> {
    with_bridge(|bridge| bridge.native_handle(coordinator, window))
}

pub fn geometry(coordinator: &AppCoordinator, window: &WindowId) -> Option<WindowGeometry> {
    with_bridge(|bridge| bridge.geometry(coordinator, window))
}

pub fn is_visible(coordinator: &AppCoordinator, window: &WindowId) -> bool {
    with_bridge(|bridge| bridge.is_visible(coordinator, window))
}

pub fn is_shown_on_screen(coordinator: &AppCoordinator, window: &WindowId) -> bool {
    with_bridge(|bridge| bridge.is_shown_on_screen(coordinator, window))
}

pub const SLIDE_RECHECK: Duration = Duration::from_millis(100);

pub fn slides_on_screen(coordinator: &AppCoordinator, state: &BrowserState) -> bool {
    slide_recheck_after(coordinator, state, Duration::ZERO).is_some()
}

pub fn slide_recheck_after(
    coordinator: &AppCoordinator,
    state: &BrowserState,
    grace: Duration,
) -> Option<Duration> {
    state.window_order.iter().find_map(|window| {
        if !grace.is_zero()
            && let Some(age) = ui::sidebar::pager::slide_frame_age(window.as_str())
            && age < grace
        {
            return Some(grace - age);
        }
        (ui::sidebar::pager::paging(window.as_str()) && is_shown_on_screen(coordinator, window))
            .then_some(SLIDE_RECHECK)
    })
}

pub fn set_frame(
    coordinator: &AppCoordinator,
    window: &WindowId,
    frame: LogicalRect,
) -> Result<WindowGeometry, FrameOpError> {
    with_bridge(|bridge| bridge.set_frame(coordinator, window, frame))
}

pub fn set_zoomed(
    coordinator: &AppCoordinator,
    window: &WindowId,
    on: bool,
) -> Result<WindowGeometry, FrameOpError> {
    with_bridge(|bridge| bridge.set_zoomed(coordinator, window, on))
}

pub fn is_key_window(coordinator: &AppCoordinator, window: &WindowId) -> Option<bool> {
    with_bridge(|bridge| bridge.is_key_window(coordinator, window))
}

pub fn behind_an_engine_window(coordinator: &AppCoordinator, window: &WindowId) -> bool {
    with_bridge(|bridge| bridge.behind_an_engine_window(coordinator, window))
}

pub fn key_window_occlusion() -> Option<KeyWindowOcclusion> {
    with_bridge(|bridge| bridge.key_window_occlusion())
}

pub fn set_window_role(handle: HostWindowHandle, role: WindowRole) {
    with_bridge(|bridge| bridge.set_window_role(handle, role));
}

pub fn set_window_accessibility_title(handle: HostWindowHandle) {
    with_bridge(|bridge| bridge.set_window_accessibility_title(handle));
}

pub fn accessibility_title(handle: HostWindowHandle) -> Option<String> {
    with_bridge(|bridge| bridge.accessibility_title(handle))
}

pub fn accessibility_subrole(handle: HostWindowHandle) -> Option<String> {
    with_bridge(|bridge| bridge.accessibility_subrole(handle))
}

pub fn caller_app_for_link(sent_by: Option<&str>) -> Option<CallerApp> {
    with_bridge(|bridge| bridge.caller_app_for_link(sent_by))
}

pub fn handoff_install(coordinator: &Arc<AppCoordinator>) {
    backend::handoff_install(coordinator);
}

pub fn handoff_opened(window: &WindowId, link_from: Option<&crate::little_handoff::LinkReturn>) {
    backend::handoff_opened(window, link_from);
}

pub fn handoff_close_asked(coordinator: &AppCoordinator, window: &WindowId) {
    backend::handoff_close_asked(coordinator, window);
}

pub fn handoff_close_cancelled(window: &WindowId) {
    backend::handoff_close_cancelled(window);
}

pub fn handoff_closed(window: &WindowId) {
    backend::handoff_closed(window);
}

pub fn handoff_disarm(window: &WindowId) {
    backend::handoff_disarm(window);
}

pub fn handoff_app_link_opened_from(tab: Option<state::TabId>) {
    backend::handoff_app_link_opened_from(tab);
}

pub use backend::{
    corner_sample, floats_above_other_apps, keep_above_other_apps, request_hidden_frame,
    settle_utility_level, toggle_keep_on_top,
};
