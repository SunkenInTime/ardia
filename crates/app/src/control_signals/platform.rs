use crate::control_signals::note_sleep;

pub fn observe(cx: &gpui::App) {
    cx.on_system_sleep(|_| note_sleep(true)).detach();
    cx.on_system_wake(|_| note_sleep(false)).detach();
}

#[cfg(not(windows))]
pub fn seconds_since_input() -> Option<f64> {
    None
}

#[cfg(windows)]
pub fn seconds_since_input() -> Option<f64> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if unsafe { GetLastInputInfo(&raw mut input) } == 0 {
        return None;
    }
    Some(idle_seconds(input.dwTime, unsafe { GetTickCount() }))
}

#[cfg(any(windows, test))]
fn idle_seconds(last: u32, now: u32) -> f64 {
    f64::from(now.wrapping_sub(last)) / 1000.0
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::idle_seconds;
    use crate::control_signals::changes;

    #[test]
    fn windows_idle_crosses_the_threshold_once_even_when_ticks_wrap() {
        for last in [0, 1, u32::MAX - 60_000, u32::MAX - 1, u32::MAX] {
            let mut known = BTreeMap::from([(60, false)]);
            let mut sample =
                |elapsed| changes(idle_seconds(last, last.wrapping_add(elapsed)), &mut known);
            assert!(sample(59_999).is_empty());
            assert_eq!(sample(60_000), [(60, true)]);
            assert!(sample(60_001).is_empty());
            assert_eq!(sample(0), [(60, false)]);
        }
    }
}
