use crate::{NATIVE_VIEW_HOST_CLASS_NAME, module_instance, register_native_view_host_class};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{ExternalSurface, ExternalSurfaceHandle, PlatformExternalSurface};
use gpui_util::ResultExt as _;
use std::{ffi::c_void, ptr::NonNull};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND},
        Graphics::DirectComposition::{
            DCompositionCreateDevice2, IDCompositionDevice, IDCompositionTarget,
            IDCompositionVisual,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_NOREDIRECTIONBITMAP, WS_POPUP,
        },
    },
    core::IUnknown,
};

struct HostWindow(HWND);

impl HostWindow {
    fn new() -> Result<Self> {
        register_native_view_host_class();
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP,
                NATIVE_VIEW_HOST_CLASS_NAME,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module_instance()),
                None,
            )
        };
        Ok(Self(window.context("creating an external surface window")?))
    }
}

impl Drop for HostWindow {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) }.log_err();
    }
}

pub(crate) struct CompositionHost {
    device: IDCompositionDevice,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    _window: HostWindow,
    view: NonNull<c_void>,
}

impl CompositionHost {
    pub(crate) fn new() -> Result<Self> {
        let window = HostWindow::new()?;
        let view = NonNull::new(window.0.0).context("a window without a handle")?;
        unsafe {
            let device: IDCompositionDevice = DCompositionCreateDevice2(None::<&IUnknown>)?;
            let target = device.CreateTargetForHwnd(window.0, true)?;
            let visual = device.CreateVisual()?;
            target.SetRoot(&visual)?;
            device.Commit()?;
            Ok(Self {
                device,
                _target: target,
                visual,
                _window: window,
                view,
            })
        }
    }
}

unsafe impl PlatformExternalSurface for CompositionHost {
    fn native_view(&self) -> NonNull<c_void> {
        self.view
    }

    unsafe fn show(&self, surface: &ExternalSurface) -> Result<()> {
        let ExternalSurfaceHandle::SharedComposition(shared_handle) = surface.handle else {
            bail!(gpui::UnsupportedExternalSurface(
                "Windows requires a shared composition surface"
            ));
        };
        ensure!(shared_handle != 0, "a composition surface needs its handle");
        let handle = HANDLE(shared_handle as usize as *mut c_void);
        unsafe {
            let content = self
                .device
                .CreateSurfaceFromHandle(handle)
                .context("opening a shared composition surface")?;
            self.visual.SetContent(&content)?;
            self.device.Commit()?;
        }
        Ok(())
    }

    fn clear(&self) {
        unsafe {
            self.visual.SetContent(None::<&IUnknown>).log_err();
            self.device.Commit().log_err();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{DevicePixels, ExternalSurfaceFrame, ExternalSurfaceSlot, size};
    use std::rc::Rc;
    use windows::Win32::{
        Foundation::CloseHandle,
        Graphics::DirectComposition::{
            COMPOSITIONOBJECT_READ, COMPOSITIONOBJECT_WRITE, DCompositionCreateSurfaceHandle,
        },
        UI::WindowsAndMessaging::IsWindow,
    };

    fn frame(generation: u64, sequence: u64, handle: HANDLE) -> ExternalSurfaceFrame {
        ExternalSurfaceFrame {
            generation,
            sequence,
            surface: ExternalSurface {
                handle: ExternalSurfaceHandle::SharedComposition(handle.0 as usize as u64),
                size: size(DevicePixels(800), DevicePixels(600)),
                scale: 1.,
            },
        }
    }

    #[test]
    fn a_shared_surface_opens_swaps_and_closes_with_its_engine() {
        let access = (COMPOSITIONOBJECT_READ | COMPOSITIONOBJECT_WRITE) as u32;
        let shared = || unsafe { DCompositionCreateSurfaceHandle(access, None) }.unwrap();
        let [old, new] = [shared(), shared()];
        let host = Rc::new(CompositionHost::new().unwrap());
        let window = HWND(host.native_view().as_ptr());
        let mut slot = ExternalSurfaceSlot::new(host.clone());
        let mut present = |frame: ExternalSurfaceFrame| unsafe { slot.present(&frame) };

        assert!(present(frame(1, 1, old)).unwrap());
        assert!(present(frame(1, 2, HANDLE::default())).is_err());
        assert!(present(frame(1, 3, HANDLE(0x7ffc as *mut c_void))).is_err());
        assert!(present(frame(2, 1, new)).unwrap());
        assert!(!present(frame(1, 4, old)).unwrap());
        slot.close();
        assert!(!unsafe { slot.present(&frame(2, 2, new)) }.unwrap());

        drop(slot);
        assert!(unsafe { IsWindow(Some(window)) }.as_bool());
        drop(host);
        assert!(!unsafe { IsWindow(Some(window)) }.as_bool());
        for handle in [old, new] {
            unsafe { CloseHandle(handle) }.unwrap();
        }
    }
}
