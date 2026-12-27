use std::cell::RefCell;
use std::rc::Rc;

use ardia_engine::NativeWindowHandle;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CapturePreviewCompletedHandler, ClearBrowsingDataCompletedHandler,
    FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler,
    FindStartCompletedHandler, ShowSaveAsUICompletedHandler,
};
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{HSTRING, Interface as _};

use super::{
    Evaluated, NativeViewHandle, Pictured, TabId, WebKitEvent, bookmarklet_body, default_zoom,
    evaluate_body, live_of, next_zoom, page_of, runtime, takes_bookmarklets,
};

pub fn load(tab: &TabId, url: &str) {
    if let Some(page) = page_of(tab) {
        page.navigate(url);
    }
}

pub fn go_back(tab: &TabId) {
    let Some((page, live)) = live_of(tab) else {
        return;
    };
    if super::flag(|out| unsafe { live.web.CanGoBack(out) }) || !page.step(true) {
        let _ = unsafe { live.web.GoBack() };
    }
}

pub fn go_forward(tab: &TabId) {
    let Some((page, live)) = live_of(tab) else {
        return;
    };
    if super::flag(|out| unsafe { live.web.CanGoForward(out) }) || !page.step(false) {
        let _ = unsafe { live.web.GoForward() };
    }
}

pub fn reload(tab: &TabId, ignore_cache: bool) {
    let Some(page) = page_of(tab) else {
        return;
    };
    let Some(live) = page.live() else {
        page.start();
        return;
    };
    page.once_rules_known(&page.source(), move || {
        if ignore_cache {
            protocol(
                &live.web,
                "Page.reload",
                &serde_json::json!({ "ignoreCache": true }),
                |_| {},
            );
        } else {
            let _ = unsafe { live.web.Reload() };
        }
    });
}

pub(crate) fn print_page(tab: &TabId) -> bool {
    let Some((page, live)) = live_of(tab) else {
        return false;
    };
    page.give_focus();
    let shown = live
        .web
        .cast::<ICoreWebView2_16>()
        .and_then(|web| unsafe { web.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) });
    if let Err(problem) = &shown {
        log::warn!("the print dialog of a page in Edge didn't open: {problem}");
    }
    shown.is_ok()
}

pub(crate) fn open_developer_tools(tab: &TabId) -> bool {
    live_of(tab).is_some_and(|(_, live)| unsafe { live.web.OpenDevToolsWindow() }.is_ok())
}

pub(crate) fn save_page_as(tab: &TabId) -> bool {
    live_of(tab)
        .and_then(|(_, live)| live.web.cast::<ICoreWebView2_25>().ok())
        .is_some_and(|web| {
            let done = ShowSaveAsUICompletedHandler::create(Box::new(|_, _| Ok(())));
            unsafe { web.ShowSaveAsUI(&done) }.is_ok()
        })
}

pub fn stop(tab: &TabId) {
    if let Some((page, live)) = live_of(tab) {
        page.navigation_asked
            .set(page.navigation_asked.get().wrapping_add(1));
        let _ = unsafe { live.web.Stop() };
    }
}

pub fn zoom_step(tab: &TabId, direction: i32) {
    if let Some(page) = page_of(tab) {
        let next = if direction == 0 {
            default_zoom()
        } else {
            next_zoom(page.zoom.get(), direction)
        };
        set_zoom(tab, next);
        page.emit(WebKitEvent::Zoom(next));
    }
}

pub fn set_zoom(tab: &TabId, zoom: f64) {
    if !zoom.is_finite() || zoom <= 0.0 {
        return;
    }
    let Some(page) = page_of(tab) else {
        return;
    };
    page.zoom.set(zoom);
    page.follows_default_zoom.set(super::at_default_zoom(zoom));
    if let Some(live) = page.live() {
        let _ = unsafe { live.controller.SetZoomFactor(zoom) };
    }
}

pub fn set_muted(tab: &TabId, muted: bool) {
    if let Some(page) = page_of(tab) {
        page.muted.set(muted);
        page.apply_mute();
    }
}

pub fn find(tab: &TabId, query: &str, forward: bool) {
    if query.is_empty() {
        stop_finding(tab);
        return;
    }
    let Some((page, live)) = live_of(tab) else {
        return;
    };
    let Ok(found) = live
        .web
        .cast::<ICoreWebView2_28>()
        .and_then(|web| unsafe { web.Find() })
    else {
        return;
    };
    if *page.finding.borrow() == query {
        let _ = unsafe {
            if forward {
                found.FindNext()
            } else {
                found.FindPrevious()
            }
        };
        return;
    }
    let first = page.finding.borrow().is_empty();
    *page.finding.borrow_mut() = query.to_owned();
    if first {
        report_matches(&page, &found);
    }
    let started = runtime::with_environment(|environment| unsafe {
        let options = environment
            .cast::<ICoreWebView2Environment15>()?
            .CreateFindOptions()?;
        options.SetFindTerm(&HSTRING::from(query))?;
        options.SetShouldHighlightAllMatches(true)?;
        options.SetSuppressDefaultFindDialog(true)?;
        found.Start(
            &options,
            &FindStartCompletedHandler::create(Box::new(|_| Ok(()))),
        )
    });
    if let Some(Err(problem)) = started {
        log::debug!("find in a page in Edge didn't start: {problem}");
    }
}

fn report_matches(page: &Rc<super::Page>, found: &ICoreWebView2Find) {
    fn tell(page: &super::Page, found: &ICoreWebView2Find) {
        let (mut count, mut active) = (0, 0);
        unsafe {
            let _ = found.MatchCount(&mut count);
            let _ = found.ActiveMatchIndex(&mut active);
        }
        let count = u32::try_from(count).unwrap_or(0);
        let active = u32::try_from(active).unwrap_or(0).min(count);
        page.emit(WebKitEvent::FindMatches(Some(count), active));
    }
    let mut token = 0i64;
    let (counted, moved) = (Rc::downgrade(page), Rc::downgrade(page));
    unsafe {
        let _ = found.add_MatchCountChanged(
            &FindMatchCountChangedEventHandler::create(Box::new(move |found, _| {
                if let (Some(page), Some(found)) = (counted.upgrade(), found) {
                    tell(&page, &found);
                }
                Ok(())
            })),
            &mut token,
        );
        let _ = found.add_ActiveMatchIndexChanged(
            &FindActiveMatchIndexChangedEventHandler::create(Box::new(move |found, _| {
                if let (Some(page), Some(found)) = (moved.upgrade(), found) {
                    tell(&page, &found);
                }
                Ok(())
            })),
            &mut token,
        );
    }
}

pub fn stop_finding(tab: &TabId) {
    let Some((page, live)) = live_of(tab) else {
        return;
    };
    page.finding.borrow_mut().clear();
    if let Ok(found) = live
        .web
        .cast::<ICoreWebView2_28>()
        .and_then(|web| unsafe { web.Find() })
    {
        let _ = unsafe { found.Stop() };
    }
    page.emit(WebKitEvent::FindMatches(Some(0), 0));
}

pub(crate) fn protocol(
    web: &ICoreWebView2,
    method: &str,
    arguments: &serde_json::Value,
    done: impl FnOnce(Option<serde_json::Value>) + 'static,
) {
    super::bridge::ask(web, None, method, arguments, done);
}

pub fn evaluate(tab: &TabId, script: &str, done: Evaluated) {
    let Some((_, live)) = live_of(tab) else {
        return done(None);
    };
    let carried = crate::counted::carried();
    let code = format!("(async () => {{ {} }})()", evaluate_body(script));
    super::bridge::evaluate_main(&live.web, code, move |value| {
        let _counting = carried.enter();
        done(value.and_then(|value| value.as_str().map(str::to_owned)));
    });
}

pub fn run_bookmarklet(tab: &TabId, script: &str) -> bool {
    let Some((page, live)) = live_of(tab) else {
        return false;
    };
    if !takes_bookmarklets(&page.committed.borrow()) {
        return false;
    }
    protocol(
        &live.web,
        "Runtime.evaluate",
        &serde_json::json!({ "expression": bookmarklet_body(script), "userGesture": true }),
        |_| {},
    );
    true
}

fn read(stream: &IStream) -> Option<Vec<u8>> {
    let mut facts = STATSTG::default();
    unsafe {
        stream.Stat(&mut facts, STATFLAG_NONAME).ok()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let size = usize::try_from(facts.cbSize).ok()?;
        let mut bytes = vec![0u8; size];
        let mut got = 0u32;
        stream
            .Read(
                bytes.as_mut_ptr().cast(),
                u32::try_from(size).ok()?,
                Some(&mut got),
            )
            .ok()
            .ok()?;
        bytes.truncate(got as usize);
        (!bytes.is_empty()).then_some(bytes)
    }
}

pub fn picture(tab: &TabId, _: f64, done: Pictured) {
    let shown = super::shown_in_window(tab);
    let ready = live_of(tab).filter(|_| shown);
    let stream = unsafe { SHCreateMemStream(None) };
    let (Some((_, live)), Some(stream)) = (ready, stream) else {
        return done(None);
    };
    let slot = Rc::new(RefCell::new(Some(done)));
    let answer = slot.clone();
    let carried = crate::counted::carried();
    let taken = stream.clone();
    let asked = unsafe {
        live.web.CapturePreview(
            COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG,
            &stream,
            &CapturePreviewCompletedHandler::create(Box::new(move |result| {
                let _counting = carried.enter();
                if let Some(done) = answer.borrow_mut().take() {
                    done(result.ok().and_then(|()| read(&taken)));
                }
                Ok(())
            })),
        )
    };
    if asked.is_err()
        && let Some(done) = slot.borrow_mut().take()
    {
        done(None);
    }
}

pub fn set_visible(tab: &TabId, visible: bool) {
    if let Some((_, live)) = live_of(tab) {
        let _ = unsafe { live.controller.SetIsVisible(visible) };
    }
}

pub fn stop_capture(tab: &TabId, kind: &str) {
    super::bridge::tell_every_frame(
        tab,
        &format!(
            "document.dispatchEvent(new CustomEvent(\"ardia:stop-capture\", {{ detail: {} }}))",
            serde_json::json!(kind)
        ),
    );
}

pub fn focus(tab: &TabId) -> Option<bool> {
    let page = page_of(tab)?;
    if !super::shown_in_window(tab) {
        page.focus_wanted.set(true);
        return None;
    }
    let _ = unsafe { SetFocus(Some(page.host)) };
    Some(true)
}

pub fn exit_fullscreen(tab: &TabId) -> bool {
    let Some((page, live)) = live_of(tab) else {
        return false;
    };
    if !page.fullscreen.get() {
        return false;
    }
    protocol(
        &live.web,
        "Runtime.evaluate",
        &serde_json::json!({ "expression": "document.exitFullscreen()", "userGesture": true }),
        |_| {},
    );
    true
}

pub fn is_held_in_fullscreen(_: &TabId) -> bool {
    false
}

pub fn view_has_fullscreen_window(_: NativeViewHandle) -> bool {
    false
}

pub fn when_fullscreen_exits(tab: &TabId, then: impl FnOnce() + Send + 'static) -> bool {
    let Some(page) = page_of(tab).filter(|page| page.fullscreen.get()) else {
        return false;
    };
    page.exit_waiters.borrow_mut().push(Box::new(then));
    true
}

pub fn focus_fullscreen_window(_: &TabId, _: Option<NativeWindowHandle>, _: Option<usize>) -> bool {
    false
}

pub const HAS_STORES: bool = false;

pub fn remove_stores(profiles: Vec<String>) -> futures::channel::oneshot::Receiver<Vec<String>> {
    let (done, left) = futures::channel::oneshot::channel();
    let _ = (profiles, done.send(Vec::new()));
    left
}

pub fn clear_browsing_data(
    profile: &str,
    history: bool,
    site_data: bool,
    cache: bool,
    since_ms: Option<f64>,
    done: Box<dyn FnOnce(bool) + Send>,
) {
    let mut kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(0);
    if history {
        kinds.0 |= COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0
            | COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0;
    }
    if site_data {
        kinds.0 |= COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0;
    }
    if cache {
        kinds.0 |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0;
    }
    if history {
        super::past::forget_all(profile);
    }
    if kinds.0 == 0 || !runtime::available() || !runtime::used_before() {
        return done(true);
    }
    runtime::web_for_profile(
        profile,
        false,
        Box::new(move |web| {
            let store = web
                .and_then(|web| web.cast::<ICoreWebView2_13>().ok())
                .and_then(|web| unsafe { web.Profile() }.ok())
                .and_then(|store| store.cast::<ICoreWebView2Profile2>().ok());
            let Some(store) = store else {
                return done(false);
            };
            let slot = Rc::new(RefCell::new(Some(done)));
            let answer = slot.clone();
            let cleared = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
                if let Some(done) = answer.borrow_mut().take() {
                    done(result.is_ok());
                }
                Ok(())
            }));
            let asked = unsafe {
                match since_ms {
                    Some(since) => store.ClearBrowsingDataInTimeRange(
                        kinds,
                        since / 1000.0,
                        crate::site_data::now_ms() / 1000.0,
                        &cleared,
                    ),
                    None => store.ClearBrowsingData(kinds, &cleared),
                }
            };
            if asked.is_err()
                && let Some(done) = slot.borrow_mut().take()
            {
                done(false);
            }
        }),
    );
}
