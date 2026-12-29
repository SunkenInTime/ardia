pub use imp::*;

#[cfg(unix)]
#[path = "os/unix.rs"]
mod imp;

#[cfg(windows)]
#[path = "os/windows.rs"]
mod imp;
