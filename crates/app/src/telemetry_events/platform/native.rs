use crate::telemetry_events::PrewarmRecord;
use crate::telemetry_events::platform::{GpuWakeups, Graphics};

pub fn running_image_uuid() -> Option<String> {
    None
}

pub(crate) fn thermal_state() -> Option<&'static str> {
    None
}

pub(crate) fn pressure_level() -> Option<i64> {
    None
}

pub(crate) fn chip() -> Option<String> {
    None
}

pub(crate) fn graphics() -> Option<Graphics> {
    None
}

pub(crate) fn update_prewarm() -> Option<PrewarmRecord> {
    None
}

pub(crate) fn wakeups() -> Option<u64> {
    None
}

pub(crate) fn main_graphics_bytes() -> Option<u64> {
    None
}

pub(crate) fn webkit_helper_bytes() -> Option<u64> {
    None
}

pub(crate) fn gpu_process_wakeups() -> Option<GpuWakeups> {
    None
}
