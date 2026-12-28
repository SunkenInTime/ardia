use ardia_platform::HostWindowHandle;
use ardia_state::shortcuts::{Modifiers, Platform};
use ardia_state::{TabId, WindowId};
use ardia_ui::NativeMenuItem;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::popup_host::{MenuAnswer, MenuBounds, NativePopupHostBridge, PageHold, PopupHostBridge};
use crate::{AppCoordinator, page_inert, page_keys, page_mirror};

impl PopupHostBridge for NativePopupHostBridge {
    fn observe_menus(&self) {}

    fn popup_menu(&self, _: &[NativeMenuItem], _: MenuBounds, answer: MenuAnswer) {
        answer(None);
    }

    fn page_surface(
        &self,
        window: &gpui::Window,
        handle: gpui::AnyWindowHandle,
        cx: &gpui::App,
    ) -> Option<HostWindowHandle> {
        let owner = crate::host_window::backend::page_surface(window)?;
        page_keys::watch(owner.raw() as isize, handle, cx.to_async());
        page_mirror::watch(owner.raw() as isize);
        Some(owner)
    }

    fn hold_page(&self, app: &AppCoordinator, window: &WindowId, hold: PageHold) {
        match hold {
            PageHold::Hold => hold_native_page(app, window),
            PageHold::Release => page_inert::release(window),
            PageHold::Forget => {
                page_inert::forget(window);
                if let Some(handle) = app.gpui_window(window) {
                    page_keys::forget(handle);
                }
            }
        }
    }

    fn page_may_focus(&self, app: &AppCoordinator, tab: &TabId) -> bool {
        page_keys::page_may_focus(app, tab).is_some()
    }

    fn switcher_keys_held(&self, binding: Modifiers, _: gpui::Modifiers) -> bool {
        let down = |key: u16| unsafe { GetKeyState(i32::from(key)) < 0 };
        ardia_ui::sidebar::tab_switcher::keys_held_in(
            Platform::Windows,
            binding,
            &gpui::Modifiers {
                control: down(VK_CONTROL),
                alt: down(VK_MENU),
                platform: down(VK_LWIN) || down(VK_RWIN),
                ..Default::default()
            },
        )
    }

    fn pointer_from_bottom(&self, app: &AppCoordinator, tab: &TabId) -> Option<f64> {
        let state = app.store().snapshot();
        let window = &state.tab(tab.as_str())?.window_id;
        let hwnd = crate::host_window::native_handle(app, window)?.as_ptr();
        let frame = app
            .bridge
            .lock()
            .page_slots
            .get(window)?
            .iter()
            .find(|(id, _)| id == tab)?
            .1;
        let mut point = POINT::default();
        let scale = crate::host_window::backend::window_scale(hwnd)?;
        if unsafe { GetCursorPos(&mut point) == 0 || ScreenToClient(hwnd, &mut point) == 0 } {
            return None;
        }
        crate::popup_host::page_slot::slot_distance(frame, (point.x, point.y), scale)
    }
}

fn hold_native_page(app: &AppCoordinator, window: &WindowId) {
    if page_inert::holds(window) {
        return;
    }
    if let Some(engine) = app.engine()
        && let Some(id) = app.engine_window(window)
        && let Ok(native) = engine.native_window_handle(id)
        && let Some(owner) = HostWindowHandle::from_ptr(native.handle().as_ptr())
    {
        page_inert::hold(app.weak(), window.clone(), owner.raw() as isize);
    }
}
