use crate::platform::system_metrics as native;

#[cfg(unix)]
#[path = "unix.rs"]
mod usage;
#[cfg(windows)]
#[path = "windows.rs"]
mod usage;

use super::ProcessWork;
use super::process_tree::Reading;

pub use native::running_image_uuid;
pub(super) use native::{chip, graphics, pressure_level, thermal_state, update_prewarm};
pub use usage::{load_average, resource_usage};

pub(super) fn process_work() -> Option<ProcessWork> {
    Some(ProcessWork {
        cpu_us: usage::process_cpu_us()?,
        wakeups: native::wakeups(),
    })
}

pub(super) fn process_tree() -> Reading {
    Reading {
        graphics_bytes: native::main_graphics_bytes(),
        webkit_bytes: native::webkit_helper_bytes(),
        gpu: native::gpu_process_wakeups(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GpuWakeups {
    pub started: u64,
    pub wakeups: u64,
}

pub(crate) struct Graphics {
    pub gpu: Option<String>,
    pub displays: u32,
    pub scale: f64,
}
