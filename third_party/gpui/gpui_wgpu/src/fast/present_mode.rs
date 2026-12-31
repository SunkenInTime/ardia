use crate::wgpu;

const NVIDIA_VENDOR_ID: u32 = 0x10de;

#[cfg(not(target_family = "wasm"))]
pub(crate) fn is_x11(handle: raw_window_handle::RawWindowHandle) -> bool {
    matches!(
        handle,
        raw_window_handle::RawWindowHandle::Xlib(_) | raw_window_handle::RawWindowHandle::Xcb(_)
    )
}

pub(crate) fn select(
    preferred: Option<wgpu::PresentMode>,
    supported: &[wgpu::PresentMode],
    adapter_info: &wgpu::AdapterInfo,
    is_x11: bool,
) -> wgpu::PresentMode {
    select_for(
        preferred,
        supported,
        adapter_info.backend,
        adapter_info.vendor,
        is_x11,
    )
}

fn select_for(
    preferred: Option<wgpu::PresentMode>,
    supported: &[wgpu::PresentMode],
    backend: wgpu::Backend,
    vendor: u32,
    is_x11: bool,
) -> wgpu::PresentMode {
    if let Some(mode) = preferred.filter(|mode| supported.contains(mode)) {
        return mode;
    }
    if is_x11
        && backend == wgpu::Backend::Vulkan
        && vendor == NVIDIA_VENDOR_ID
        && preferred == Some(wgpu::PresentMode::Mailbox)
        && supported.contains(&wgpu::PresentMode::Immediate)
    {
        return wgpu::PresentMode::Immediate;
    }
    wgpu::PresentMode::Fifo
}

#[cfg(test)]
mod tests {
    use super::{NVIDIA_VENDOR_ID, select_for};
    use crate::wgpu::{Backend, PresentMode};

    #[test]
    fn keeps_preferred_mode_when_supported() {
        assert_eq!(
            select_for(
                Some(PresentMode::Mailbox),
                &[
                    PresentMode::Fifo,
                    PresentMode::Mailbox,
                    PresentMode::Immediate
                ],
                Backend::Vulkan,
                NVIDIA_VENDOR_ID,
                true,
            ),
            PresentMode::Mailbox
        );
    }

    #[test]
    fn falls_back_to_immediate_on_x11_nvidia_vulkan_when_mailbox_is_absent() {
        assert_eq!(
            select_for(
                Some(PresentMode::Mailbox),
                &[PresentMode::Fifo, PresentMode::Immediate],
                Backend::Vulkan,
                NVIDIA_VENDOR_ID,
                true,
            ),
            PresentMode::Immediate
        );
        assert_eq!(
            select_for(
                Some(PresentMode::Mailbox),
                &[
                    PresentMode::Fifo,
                    PresentMode::FifoRelaxed,
                    PresentMode::Immediate,
                ],
                Backend::Vulkan,
                NVIDIA_VENDOR_ID,
                true,
            ),
            PresentMode::Immediate
        );
    }

    #[test]
    fn falls_back_to_fifo_on_x11_nvidia_vulkan_when_immediate_is_also_absent() {
        assert_eq!(
            select_for(
                Some(PresentMode::Mailbox),
                &[PresentMode::Fifo],
                Backend::Vulkan,
                NVIDIA_VENDOR_ID,
                true,
            ),
            PresentMode::Fifo
        );
    }

    #[test]
    fn keeps_fifo_fallback_off_x11_or_non_nvidia_or_non_vulkan() {
        assert_eq!(
            select_for(
                Some(PresentMode::Mailbox),
                &[PresentMode::Fifo, PresentMode::Immediate],
                Backend::Vulkan,
                NVIDIA_VENDOR_ID,
                false,
            ),
            PresentMode::Fifo
        );
        assert_eq!(
            select_for(
                Some(PresentMode::Mailbox),
                &[PresentMode::Fifo, PresentMode::Immediate],
                Backend::Vulkan,
                0x8086,
                true,
            ),
            PresentMode::Fifo
        );
        assert_eq!(
            select_for(
                Some(PresentMode::Mailbox),
                &[PresentMode::Fifo, PresentMode::Immediate],
                Backend::Vulkan,
                0x1002,
                true,
            ),
            PresentMode::Fifo
        );
        assert_eq!(
            select_for(
                Some(PresentMode::Mailbox),
                &[PresentMode::Fifo, PresentMode::Immediate],
                Backend::Gl,
                NVIDIA_VENDOR_ID,
                true,
            ),
            PresentMode::Fifo
        );
        assert_eq!(
            select_for(
                None,
                &[PresentMode::Fifo, PresentMode::Immediate],
                Backend::Vulkan,
                NVIDIA_VENDOR_ID,
                true,
            ),
            PresentMode::Fifo
        );
        assert_eq!(
            select_for(
                Some(PresentMode::Fifo),
                &[PresentMode::Fifo, PresentMode::Immediate],
                Backend::Vulkan,
                NVIDIA_VENDOR_ID,
                true,
            ),
            PresentMode::Fifo
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn detects_x11_raw_window_handles() {
        use std::num::NonZeroU32;
        use std::ptr::NonNull;

        let xcb = raw_window_handle::RawWindowHandle::Xcb(raw_window_handle::XcbWindowHandle::new(
            NonZeroU32::new(1).unwrap(),
        ));
        let xlib =
            raw_window_handle::RawWindowHandle::Xlib(raw_window_handle::XlibWindowHandle::new(1));
        let wayland = raw_window_handle::RawWindowHandle::Wayland(
            raw_window_handle::WaylandWindowHandle::new(NonNull::dangling()),
        );

        assert!(super::is_x11(xcb));
        assert!(super::is_x11(xlib));
        assert!(!super::is_x11(wayland));
    }
}
