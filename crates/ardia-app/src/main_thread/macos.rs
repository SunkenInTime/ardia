#[path = "../main_thread.rs"]
mod shared;
pub use shared::*;

pub mod mac {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};

    pub fn on_main_thread() -> bool {
        objc2::MainThreadMarker::new().is_some()
    }

    pub fn app() -> *mut AnyObject {
        unsafe { msg_send![class!(NSApplication), sharedApplication] }
    }

    pub fn app_active() -> bool {
        let app = app();
        !app.is_null() && unsafe { msg_send![app, isActive] }
    }

    pub fn app_in_front() -> bool {
        let front: Option<Retained<AnyObject>> = unsafe {
            let workspace: Option<Retained<AnyObject>> =
                msg_send![class!(NSWorkspace), sharedWorkspace];
            workspace.and_then(|workspace| msg_send![&*workspace, frontmostApplication])
        };
        front.is_some_and(|app| {
            let pid: i32 = unsafe { msg_send![&*app, processIdentifier] };
            u32::try_from(pid).is_ok_and(|pid| pid == std::process::id())
        })
    }
}
