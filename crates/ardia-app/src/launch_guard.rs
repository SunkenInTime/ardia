#[cfg_attr(windows, path = "launch_guard/windows.rs")]
#[cfg_attr(not(windows), path = "launch_guard/unsupported.rs")]
mod adapter;

pub(crate) use adapter::note;
