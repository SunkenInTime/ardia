use std::cell::OnceCell;

use windows::Win32::{
    Foundation::HWND,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::Shell::{
        ITaskbarList3, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, TBPFLAG,
        TaskbarList,
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TaskbarProgress {
    Hidden,
    Unmeasured,
    Running(f64),
    Paused(f64),
}

const STEPS: u64 = 1000;

impl TaskbarProgress {
    fn flag(self) -> TBPFLAG {
        match self {
            Self::Hidden => TBPF_NOPROGRESS,
            Self::Unmeasured => TBPF_INDETERMINATE,
            Self::Running(_) => TBPF_NORMAL,
            Self::Paused(_) => TBPF_PAUSED,
        }
    }

    fn steps(self) -> Option<u64> {
        match self {
            Self::Hidden | Self::Unmeasured => None,
            Self::Running(part) | Self::Paused(part) => {
                Some((part.clamp(0.0, 1.0) * STEPS as f64).round() as u64)
            }
        }
    }
}

thread_local! {
    static TASKBAR: OnceCell<Option<ITaskbarList3>> = const { OnceCell::new() };
}

fn taskbar() -> windows::core::Result<ITaskbarList3> {
    unsafe {
        let list: ITaskbarList3 = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER)?;
        list.HrInit()?;
        Ok(list)
    }
}

pub fn set_taskbar_progress(window: isize, progress: TaskbarProgress) -> bool {
    let hwnd = HWND(window as *mut _);
    TASKBAR.with(|slot| {
        let list = slot.get_or_init(|| {
            taskbar()
                .inspect_err(|error| log::warn!("The taskbar can't show progress: {error}"))
                .ok()
        });
        let Some(list) = list else {
            return false;
        };
        let shown = unsafe {
            list.SetProgressState(hwnd, progress.flag())
                .and_then(|()| match progress.steps() {
                    Some(steps) => list.SetProgressValue(hwnd, steps, STEPS),
                    None => Ok(()),
                })
        };
        if let Err(error) = &shown {
            log::debug!("A taskbar button didn't take its progress: {error}");
        }
        shown.is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_measured_progress_has_a_length_and_it_stays_on_the_button() {
        assert_eq!(TaskbarProgress::Hidden.steps(), None);
        assert_eq!(TaskbarProgress::Unmeasured.steps(), None);
        assert_eq!(TaskbarProgress::Running(0.25).steps(), Some(250));
        assert_eq!(TaskbarProgress::Paused(0.5).steps(), Some(500));
        assert_eq!(TaskbarProgress::Running(7.0).steps(), Some(STEPS));
        assert_eq!(TaskbarProgress::Running(-1.0).steps(), Some(0));
    }
}
