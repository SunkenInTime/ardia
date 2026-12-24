use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionManager2, IMMDeviceEnumerator,
    MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

const LOOK_EVERY_MS: u64 = 2_000;
const TRUST_FOR_MS: u64 = 6_000;

const UNKNOWN: u8 = 0;
const NOBODY: u8 = 1;
const SOMEONE: u8 = 2;

static ANSWER: AtomicU8 = AtomicU8::new(UNKNOWN);
static ANSWERED_AT: AtomicU64 = AtomicU64::new(0);
static LOOKING: AtomicBool = AtomicBool::new(false);

fn recording() -> windows::core::Result<bool> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let microphones = devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for at in 0..microphones.GetCount()? {
            let manager: IAudioSessionManager2 =
                microphones.Item(at)?.Activate(CLSCTX_ALL, None)?;
            let sessions = manager.GetSessionEnumerator()?;
            for session in 0..sessions.GetCount()? {
                if sessions.GetSession(session)?.GetState()? == AudioSessionStateActive {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

fn told_by_a_test() -> bool {
    crate::synthetic_input::enabled() && std::env::var_os("ARDIA_TEST_QUIET_MICROPHONES").is_some()
}

fn look() -> u8 {
    if told_by_a_test() {
        return NOBODY;
    }
    match super::capturing::another_program() {
        Ok(true) => return SOMEONE,
        Ok(false) => {}
        Err(problem) => {
            log::debug!(
                "who captures windows can't be read, so covered pages keep drawing: {problem}"
            );
            return UNKNOWN;
        }
    }
    let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if ready.is_err() {
        return UNKNOWN;
    }
    let found = recording();
    unsafe { CoUninitialize() };
    match found {
        Ok(true) => SOMEONE,
        Ok(false) => NOBODY,
        Err(problem) => {
            log::debug!("the microphones can't be read, so covered pages keep drawing: {problem}");
            UNKNOWN
        }
    }
}

pub(super) fn ask() {
    let now = unsafe { GetTickCount64() };
    let known = ANSWER.load(Ordering::Acquire) != UNKNOWN;
    let age = now.saturating_sub(ANSWERED_AT.load(Ordering::Acquire));
    if (known && age < LOOK_EVERY_MS) || LOOKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let started =
        crate::counted::thread_under("ardia-microphones", crate::counted::token(), || {
            ANSWER.store(look(), Ordering::Release);
            ANSWERED_AT.store(unsafe { GetTickCount64() }, Ordering::Release);
            LOOKING.store(false, Ordering::Release);
        });
    if started.is_err() {
        LOOKING.store(false, Ordering::Release);
    }
}

fn nobody_listens(answer: u8, age: u64) -> bool {
    answer == NOBODY && age <= TRUST_FOR_MS
}

pub(super) fn nobody() -> bool {
    let now = unsafe { GetTickCount64() };
    nobody_listens(
        ANSWER.load(Ordering::Acquire),
        now.saturating_sub(ANSWERED_AT.load(Ordering::Acquire)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fresh_and_certain_answer_lets_a_page_rest() {
        assert!(nobody_listens(NOBODY, 0));
        assert!(nobody_listens(NOBODY, TRUST_FOR_MS));
        assert!(!nobody_listens(NOBODY, TRUST_FOR_MS + 1));
        assert!(!nobody_listens(SOMEONE, 0));
        assert!(!nobody_listens(UNKNOWN, 0));
    }
}
