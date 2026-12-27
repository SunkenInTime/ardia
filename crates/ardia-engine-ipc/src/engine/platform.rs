use ardia_platform::OsKind;

use crate::surface::SurfaceHandle;

pub(super) fn surface_handle(tab: u64, width: u32, height: u32, scale_bits: u32) -> SurfaceHandle {
    let context_id = u32::try_from(tab & u64::from(u32::MAX)).unwrap_or(0);
    match OsKind::current() {
        OsKind::Windows => SurfaceHandle::WindowsDxgiHandle {
            shared_handle: tab,
            adapter_luid: 0,
            width,
            height,
            scale_bits,
        },
        OsKind::Linux => SurfaceHandle::LinuxDmaBuf {
            fourcc: u32::from_le_bytes(*b"AR24"),
            modifier: 0,
            width,
            height,
            stride: width.saturating_mul(4),
            offset: 0,
            scale_bits,
        },
        OsKind::Mac => SurfaceHandle::MacOsCaContext {
            context_id,
            width,
            height,
            scale_bits,
        },
    }
}
