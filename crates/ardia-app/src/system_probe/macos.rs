use crate::system_probe::LoginItem;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{class, msg_send};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

pub fn settings_can_change_system() -> bool {
    true
}

pub fn login_item_supported() -> bool {
    true
}

#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}

fn main_app_service() -> Option<Retained<AnyObject>> {
    let class: &AnyClass = AnyClass::get(c"SMAppService")?;
    unsafe { msg_send![class, mainAppService] }
}

fn bundle_url() -> Option<Retained<NSURL>> {
    let bundle: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSBundle), mainBundle] };
    let bundle = bundle?;
    unsafe { msg_send![&*bundle, bundleURL] }
}

fn standardized_path(url: &NSURL) -> Option<String> {
    let standard: Option<Retained<NSURL>> = unsafe { msg_send![url, standardizedURL] };
    let path: Option<Retained<NSString>> = unsafe { msg_send![&*standard?, path] };
    path.map(|path| path.to_string())
}

pub fn is_default_browser() -> bool {
    let Some(app) = bundle_url() else {
        return false;
    };
    let Some(probe) = NSURL::URLWithString(&NSString::from_str("https://example.com")) else {
        return false;
    };
    let workspace = NSWorkspace::sharedWorkspace();
    let handler: Option<Retained<NSURL>> =
        unsafe { msg_send![&*workspace, URLForApplicationToOpenURL: &*probe] };
    match (handler, standardized_path(&app)) {
        (Some(handler), Some(app)) => standardized_path(&handler).as_deref() == Some(&app),
        _ => false,
    }
}

pub fn make_default_browser(done: impl FnOnce(bool) + Send + 'static) {
    let consent = ardia_telemetry::counts::consent_in_scope();
    request_default(
        bundle_url(),
        set_scheme,
        || ardia_telemetry::counts::add_for(consent.as_ref(), "default_browser_prompts_opened", 1),
        crate::system_probe::reprobe_default_browser,
        done,
    );
}

type Completion = Box<dyn FnOnce(bool) + Send>;

fn request_default<T: Clone + Send + 'static>(
    app: Option<T>,
    dispatch: impl Fn(T, &'static str, Completion) + Clone + Send + 'static,
    opened: impl FnOnce(),
    probe: impl FnOnce() -> bool + Send + 'static,
    done: impl FnOnce(bool) + Send + 'static,
) {
    let finish = move |succeeded| {
        let is_default = probe();
        done(succeeded && is_default);
    };
    let Some(app) = app else {
        return finish(false);
    };
    let secure = dispatch.clone();
    dispatch(
        app.clone(),
        "http",
        Box::new(move |success| {
            if success {
                secure(app, "https", Box::new(finish));
            } else {
                finish(false);
            }
        }),
    );
    opened();
}

fn set_scheme(app: Retained<NSURL>, scheme: &str, done: Completion) {
    let done = parking_lot::Mutex::new(Some(done));
    let carried = crate::counted::carried();
    let finished: block2::RcBlock<dyn Fn(*mut AnyObject)> =
        block2::RcBlock::new(move |error: *mut AnyObject| {
            let _counting = carried.enter();
            let complete = done.lock().take();
            if let Some(complete) = complete {
                complete(error.is_null());
            }
        });
    let workspace = NSWorkspace::sharedWorkspace();
    let scheme = NSString::from_str(scheme);
    let _: () = unsafe {
        msg_send![&*workspace, setDefaultApplicationAtURL: &*app, toOpenURLsWithScheme: &*scheme, completionHandler: &*finished]
    };
}

pub fn app_version() -> Option<String> {
    let bundle: Option<Retained<AnyObject>> = unsafe { msg_send![class!(NSBundle), mainBundle] };
    let bundle = bundle?;
    let key = NSString::from_str("CFBundleShortVersionString");
    let value: Option<Retained<AnyObject>> =
        unsafe { msg_send![&*bundle, objectForInfoDictionaryKey: &*key] };
    let value = value?;
    let is_string: bool = unsafe { msg_send![&*value, isKindOfClass: class!(NSString)] };
    if !is_string {
        return None;
    }
    let text: Retained<NSString> = unsafe { Retained::cast_unchecked(value) };
    Some(text.to_string()).filter(|text| !text.is_empty())
}

pub fn login_item() -> LoginItem {
    if crate::system_probe::is_login_item_isolated() {
        return LoginItem::NotRegistered;
    }
    let Some(service) = main_app_service() else {
        return LoginItem::NotRegistered;
    };
    let status: isize = unsafe { msg_send![&*service, status] };
    LoginItem::from_status(status)
}

pub fn set_open_at_login(on: bool) -> bool {
    if crate::system_probe::is_login_item_isolated() {
        log::info!("open-at-login: refused in a scratch data-dir instance");
        return false;
    }
    let Some(service) = main_app_service() else {
        return false;
    };
    let mut error: *mut AnyObject = std::ptr::null_mut();
    let done: bool = if on {
        unsafe { msg_send![&*service, registerAndReturnError: &mut error] }
    } else {
        unsafe { msg_send![&*service, unregisterAndReturnError: &mut error] }
    };
    done
}

#[test]
fn default_browser_counts_one_submission_and_only_a_confirmed_success() {
    for bundled in [false, true] {
        for (http, https) in [(false, false), (false, true), (true, false), (true, true)] {
            for is_default in [false, true] {
                let mut opened = 0;
                let (sent, requests) = std::sync::mpsc::channel();
                let (send, results) = std::sync::mpsc::channel();
                let checked = send.clone();
                request_default(
                    bundled.then_some(()),
                    move |(), scheme, complete| {
                        sent.send(scheme).unwrap();
                        complete(if scheme == "http" { http } else { https });
                    },
                    || opened += 1,
                    move || {
                        checked.send(None).unwrap();
                        is_default
                    },
                    move |accepted| send.send(Some(accepted)).unwrap(),
                );
                let expected = if !bundled {
                    &[][..]
                } else if http {
                    &["http", "https"][..]
                } else {
                    &["http"][..]
                };
                assert_eq!(requests.into_iter().collect::<Vec<_>>(), expected);
                assert_eq!(opened, usize::from(bundled));
                assert_eq!(
                    results.into_iter().collect::<Vec<_>>(),
                    [None, Some(bundled && http && https && is_default)]
                );
            }
        }
    }
}
