use crate::desktop::{ApiTransport, ArdiaEngineApi, DesktopEngine};
use crate::error::{EngineError, EngineResult};
use crate::types::EngineBackend;

pub type LinuxEngine = DesktopEngine<ApiTransport>;

pub fn on_main_thread() -> bool {
    unsafe { libc::syscall(libc::SYS_gettid) == libc::getpid() as libc::c_long }
}

#[allow(clippy::missing_safety_doc)]
pub unsafe fn from_api(api: *const ArdiaEngineApi) -> EngineResult<LinuxEngine> {
    if !on_main_thread() {
        return Err(EngineError::WrongThread);
    }
    let engine = DesktopEngine::new(unsafe { ApiTransport::new(api, EngineBackend::Linux) }?)?;
    crate::offer_page_script(&engine, crate::LINUX_PAGE_SCRIPT);
    Ok(engine)
}
