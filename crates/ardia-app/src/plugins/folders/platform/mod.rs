use ardia_platform::OsKind;

#[cfg(unix)]
#[path = "unix.rs"]
mod native;
#[cfg(windows)]
#[path = "windows.rs"]
mod native;
#[cfg(not(any(unix, windows)))]
#[path = "other.rs"]
mod native;

pub use native::*;

#[cfg(target_arch = "aarch64")]
pub const PLATFORM_ARTIFACT: &str = match OsKind::current() {
    OsKind::Mac => "macos-arm64",
    OsKind::Linux => "linux-arm64",
    OsKind::Windows => "windows-arm64",
};

#[cfg(target_arch = "x86_64")]
pub const PLATFORM_ARTIFACT: &str = match OsKind::current() {
    OsKind::Mac => "macos-x64",
    OsKind::Linux => "linux-x64",
    OsKind::Windows => "windows-x64",
};

pub(super) const COMMAND_LINE_NESTS_CONFIG: bool = OsKind::current().is_linux();

pub(super) fn config_home() -> Option<std::ffi::OsString> {
    config_home_on(OsKind::current(), std::env::var_os("XDG_CONFIG_HOME"))
}

pub(super) fn config_home_on(
    system: OsKind,
    named: Option<std::ffi::OsString>,
) -> Option<std::ffi::OsString> {
    named.filter(|_| system.is_linux())
}
