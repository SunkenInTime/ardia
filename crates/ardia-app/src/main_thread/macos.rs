#[path = "../main_thread.rs"]
mod shared;
pub use shared::*;

pub mod mac {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};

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

    fn is_web_app_of(browser: &str, front: &str) -> bool {
        front
            .strip_prefix(browser)
            .and_then(|rest| rest.strip_prefix(".app."))
            .is_some_and(|app| !app.is_empty())
    }

    pub fn ardia_or_its_web_app_in_front() -> bool {
        let front: Option<Retained<NSRunningApplication>> =
            NSWorkspace::sharedWorkspace().frontmostApplication();
        front.is_some_and(|app| {
            u32::try_from(app.processIdentifier()).is_ok_and(|pid| pid == std::process::id())
                || crate::cli::main_bundle_id()
                    .zip(app.bundleIdentifier())
                    .is_some_and(|(ours, front)| is_web_app_of(&ours, &front.to_string()))
        })
    }

    #[cfg(test)]
    #[test]
    fn only_a_web_app_this_ardia_made_counts_as_its_own() {
        for (front, ours) in [
            ("com.ardia.browser.app.ejlghfpbcoejofbb", true),
            ("com.ardia.browser", false),
            ("com.ardia.browser.app.", false),
            ("com.ardia.browser.helper", false),
            ("com.ardia.browser.nightly.app.ejlghfpbcoejofbb", false),
            ("com.google.Chrome.app.ejlghfpbcoejofbb", false),
            ("com.apple.calculator", false),
        ] {
            assert_eq!(is_web_app_of("com.ardia.browser", front), ours, "{front}");
        }
    }
}
