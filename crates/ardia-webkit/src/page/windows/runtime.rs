use std::cell::RefCell;
use std::path::PathBuf;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler,
};
use windows::Win32::Foundation::HWND;
use windows::core::{HSTRING, Interface as _, PCWSTR, PWSTR};

use super::{Live, private_base, store_identifier, text, uuid_string, window};

type WhenReady = Box<dyn FnOnce(Option<ICoreWebView2Environment>)>;
type WhenWeb = Box<dyn FnOnce(Option<ICoreWebView2>)>;

const FOLDER: &str = "Edge";

#[derive(Default)]
enum Environment {
    #[default]
    Idle,
    Starting,
    Ready(ICoreWebView2Environment),
}

#[derive(Default)]
struct Runtime {
    folder: Option<PathBuf>,
    environment: Environment,
    waiting: Vec<WhenReady>,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::default();
}

pub fn available() -> bool {
    static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        let version = text(|out: *mut PWSTR| unsafe {
            GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), out)
        });
        if version.is_empty() {
            log::info!("Edge's web view isn't installed, so every page opens in Chromium");
        }
        !version.is_empty()
    })
}

pub(super) fn folder_beside(chromium: &std::path::Path) -> PathBuf {
    chromium.with_file_name(FOLDER)
}

pub(super) fn set_folder(chromium: Option<PathBuf>) {
    let folder = chromium.as_deref().map(folder_beside);
    let begin = RUNTIME.with_borrow_mut(|runtime| {
        runtime.folder = folder;
        !runtime.waiting.is_empty()
    });
    if begin {
        start();
    }
}

fn start() {
    let folder = RUNTIME.with_borrow_mut(|runtime| {
        if !matches!(runtime.environment, Environment::Idle) {
            return None;
        }
        let folder = runtime.folder.clone()?;
        runtime.environment = Environment::Starting;
        Some(folder)
    });
    let Some(folder) = folder else {
        return;
    };
    let answered =
        CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(|result, environment| {
            if let Err(problem) = &result {
                log::warn!("Edge's web view didn't start: {problem}");
            }
            settle(result.ok().and(environment));
            Ok(())
        }));
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_are_browser_extensions_enabled(true);
        options.set_is_custom_crash_reporting_enabled(true);
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let asked = unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(folder.as_path()),
            &options,
            &answered,
        )
    };
    if let Err(problem) = asked {
        log::warn!("Edge's web view couldn't be asked to start: {problem}");
        settle(None);
    }
}

fn settle(environment: Option<ICoreWebView2Environment>) {
    let waiting = RUNTIME.with_borrow_mut(|runtime| {
        runtime.environment = match &environment {
            Some(environment) => Environment::Ready(environment.clone()),
            None => Environment::Idle,
        };
        std::mem::take(&mut runtime.waiting)
    });
    for ready in waiting {
        ready(environment.clone());
    }
}

fn when_ready(ready: WhenReady) {
    let known = RUNTIME.with_borrow_mut(|runtime| match &runtime.environment {
        Environment::Ready(environment) => Ok((environment.clone(), ready)),
        _ => {
            runtime.waiting.push(ready);
            Err(())
        }
    });
    match known {
        Ok((environment, ready)) => ready(Some(environment)),
        Err(()) => start(),
    }
}

pub(crate) fn with_environment<T>(run: impl FnOnce(&ICoreWebView2Environment) -> T) -> Option<T> {
    let environment = RUNTIME.with_borrow(|runtime| match &runtime.environment {
        Environment::Ready(environment) => Some(environment.clone()),
        _ => None,
    })?;
    Some(run(&environment))
}

fn profile_name(profile: &str) -> String {
    uuid_string(&store_identifier("edge", private_base(profile)))
}

pub(super) fn controller(
    host: HWND,
    profile: &str,
    private: bool,
    done: impl FnOnce(Option<Live>) + 'static,
) {
    let name = profile_name(profile);
    when_ready(Box::new(move |environment| {
        let Some(environment) = environment else {
            return done(None);
        };
        let slot = std::rc::Rc::new(RefCell::new(Some(done)));
        let answer = slot.clone();
        let made = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |result, controller| {
                if let Err(problem) = &result {
                    log::warn!("a page in Edge couldn't be made: {problem}");
                }
                let live = result.ok().and(controller).and_then(|controller| {
                    let web = unsafe { controller.CoreWebView2() }.ok()?;
                    settings(&web);
                    Some(Live { controller, web })
                });
                if let Some(done) = answer.borrow_mut().take() {
                    done(live);
                }
                Ok(())
            },
        ));
        let asked =
            environment
                .cast::<ICoreWebView2Environment10>()
                .and_then(|environment| unsafe {
                    let options = environment.CreateCoreWebView2ControllerOptions()?;
                    options.SetProfileName(&HSTRING::from(name))?;
                    options.SetIsInPrivateModeEnabled(private)?;
                    environment.CreateCoreWebView2ControllerWithOptions(host, &options, &made)
                });
        if let Err(problem) = asked {
            log::warn!("a page in Edge couldn't be asked for: {problem}");
            if let Some(done) = slot.borrow_mut().take() {
                done(None);
            }
        }
    }));
}

fn settings(web: &ICoreWebView2) {
    let Ok(settings) = (unsafe { web.Settings() }) else {
        return;
    };
    unsafe {
        let _ = settings.SetIsWebMessageEnabled(false);
        let _ = settings.SetAreHostObjectsAllowed(false);
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = settings.SetAreBrowserAcceleratorKeysEnabled(false);
        }
        if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = settings.SetIsPasswordAutosaveEnabled(false);
            let _ = settings.SetIsGeneralAutofillEnabled(false);
        }
    }
    set_fraud_warnings(
        web,
        super::super::FRAUD_WARNINGS.load(std::sync::atomic::Ordering::Relaxed),
    );
}

pub(super) fn set_fraud_warnings(web: &ICoreWebView2, on: bool) {
    let settings = unsafe { web.Settings() }.and_then(|s| s.cast::<ICoreWebView2Settings8>());
    match settings {
        Ok(settings) => {
            let _ = unsafe { settings.SetIsReputationCheckingRequired(on) };
        }
        Err(problem) => log::debug!("this Edge has no address checks to set: {problem}"),
    }
}

pub(crate) fn web_for_profile(profile: &str, private: bool, run: WhenWeb) {
    let open = super::PAGES.with_borrow(|pages| {
        pages
            .values()
            .filter(|page| page.profile == profile && page.private == private)
            .find_map(|page| page.live())
    });
    if let Some(live) = open {
        return run(Some(live.web));
    }
    if let Some(web) = window::helper_for(profile, private) {
        return run(Some(web));
    }
    let Some(host) = window::create() else {
        return run(None);
    };
    let owned = profile.to_owned();
    controller(host, profile, private, move |live| {
        let Some(live) = live else {
            window::retire(host, None);
            return run(None);
        };
        let _ = unsafe { live.controller.SetIsVisible(false) };
        window::close_later(host, owned, private, live.clone());
        run(Some(live.web));
    });
}

pub(crate) fn open_webs(profile: &str, private: bool) -> Vec<ICoreWebView2> {
    super::PAGES.with_borrow(|pages| {
        pages
            .values()
            .filter(|page| page.profile == profile && page.private == private)
            .filter_map(|page| page.live())
            .map(|live| live.web)
            .collect()
    })
}

pub(crate) fn blocker_page(
    profile: &str,
    address: &str,
    code: String,
    done: impl FnOnce(Option<String>) + 'static,
) {
    let Some(host) = window::create() else {
        return done(None);
    };
    let address = HSTRING::from(address);
    controller(host, profile, false, move |live| {
        let Some(live) = live else {
            window::retire(host, None);
            return done(None);
        };
        let slot = std::rc::Rc::new(RefCell::new(Some((code, done, live.clone()))));
        let ready = slot.clone();
        let mut token = 0i64;
        let loaded =
            webview2_com::NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                let taken = ready.borrow_mut().take();
                let Some((code, done, live)) = taken else {
                    return Ok(());
                };
                let web = live.web.clone();
                super::bridge::ask(
                    &web,
                    None,
                    "Runtime.evaluate",
                    &serde_json::json!({
                        "expression": code,
                        "awaitPromise": true,
                        "returnByValue": true,
                    }),
                    move |reply| {
                        let answer = reply.and_then(|reply| {
                            reply.pointer("/result/value")?.as_str().map(str::to_owned)
                        });
                        window::retire(host, Some(live));
                        done(answer);
                    },
                );
                Ok(())
            }));
        let asked = unsafe {
            let _ = live.controller.SetIsVisible(false);
            live.web
                .add_NavigationCompleted(&loaded, &mut token)
                .and_then(|()| live.web.Navigate(&address))
        };
        if asked.is_err() {
            let taken = slot.borrow_mut().take();
            if let Some((_, done, live)) = taken {
                window::retire(host, Some(live));
                done(None);
            }
        }
    });
}

pub(crate) fn used_before() -> bool {
    RUNTIME.with_borrow(|runtime| {
        matches!(runtime.environment, Environment::Ready(_))
            || runtime
                .folder
                .as_ref()
                .is_some_and(|folder| folder.is_dir())
    })
}

pub(super) fn close() {
    RUNTIME.with_borrow_mut(|runtime| {
        runtime.environment = Environment::Idle;
        runtime.waiting.clear();
    });
}
