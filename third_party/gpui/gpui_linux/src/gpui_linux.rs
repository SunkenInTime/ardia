#![cfg(any(target_os = "linux", target_os = "freebsd"))]
mod fast;
mod linux;

pub use fast::x11_keyboard_loss::x11_popup_lost_keyboard_since;
pub use linux::{
    ATTACHED_NEEDS_X11, FdInterest, HostLoop, HostWatch, HostWaylandDisplay, NativeViewFrame,
    NativeViewNotice, attached_linux_platform, current_platform, linux_platform,
    settle_native_view_notices,
};
#[cfg(feature = "wayland")]
pub use linux::{WaylandShellSurfaces, wayland_pointer_target, wayland_shell_surfaces};
