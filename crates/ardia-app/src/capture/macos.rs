use std::sync::{Arc, Weak};

use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSPoint;

use ardia_engine::{
    BrowserEngine, CaptureArea, CaptureFrame, CapturedImage, EngineError, EngineTabId, Reply,
};
use ardia_state::TabId;
use ardia_ui::window::capture::CaptureTo;
use gpui::RenderImage;

use crate::capture::{PageCapture, PagePicture};
use crate::coordinator::AppCoordinator;

pub(crate) static PAGES: EngineCopies = EngineCopies;

pub(crate) struct EngineCopies;

const SCROLL_WHEEL: usize = 22;

impl PageCapture for EngineCopies {
    fn take_frame(
        &self,
        app: &AppCoordinator,
        tab: EngineTabId,
        _: u64,
    ) -> Reply<Option<CaptureFrame>> {
        match app.engine() {
            Some(engine) => engine.capture_frame(tab),
            None => Reply::err(EngineError::Unsupported("capture pages without an engine")),
        }
    }

    fn cut_frame(
        &self,
        app: &AppCoordinator,
        frame: u64,
        _: &Arc<RenderImage>,
        area: CaptureArea,
        to: CaptureTo,
    ) -> Reply<CapturedImage> {
        match (app.engine(), to) {
            (Some(engine), CaptureTo::Clipboard) => engine.copy_capture(frame, area),
            (Some(_), CaptureTo::File) => {
                Reply::err(EngineError::Unsupported("save an area without copying it"))
            }
            (None, _) => Reply::err(EngineError::Unsupported("capture pages without an engine")),
        }
    }

    fn release_frame(&self, app: &AppCoordinator, frame: u64) {
        if let Some(engine) = app.engine() {
            engine.release_capture(frame);
        }
    }

    fn begin_copy(&self, engine: &dyn BrowserEngine, tab: EngineTabId, job: u64) -> bool {
        engine.begin_capture_copy(tab, job)
    }

    fn copy_is_live(&self, engine: &dyn BrowserEngine, job: u64) -> bool {
        engine.capture_copy_is_live(job)
    }

    fn wants_bitmap(&self, _: &AppCoordinator) -> bool {
        false
    }

    fn copy_image(
        &self,
        app: &AppCoordinator,
        picture: PagePicture,
        points: (f64, f64),
        job: u64,
        _: Weak<()>,
    ) -> Reply<CapturedImage> {
        match app.engine() {
            Some(engine) => engine.copy_capture_image(picture.png, points, job),
            None => Reply::err(ardia_engine::EngineError::Unsupported(
                "capture pages without an engine",
            )),
        }
    }

    fn reaches_system_clipboard(&self, _: &AppCoordinator) -> bool {
        true
    }

    fn forward_scroll(&self, app: &AppCoordinator, tab: &TabId, _: (f32, f32), _: (f32, f32)) {
        forward_current_scroll(app, tab);
    }
}

fn forward_current_scroll(app: &AppCoordinator, tab: &TabId) {
    let Some(page) = app.tab_views(tab).and_then(|views| views.page_view) else {
        return;
    };
    let view = page.0.cast::<AnyObject>();
    if view.is_null() {
        return;
    }
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let event: *mut AnyObject = msg_send![app, currentEvent];
        if event.is_null() {
            return;
        }
        let kind: usize = msg_send![event, type];
        if kind != SCROLL_WHEEL {
            return;
        }
        let location: NSPoint = msg_send![event, locationInWindow];
        let holder: *mut AnyObject = msg_send![view, superview];
        let nothing: *const AnyObject = std::ptr::null();
        let local: NSPoint = if holder.is_null() {
            location
        } else {
            msg_send![holder, convertPoint: location, fromView: nothing]
        };
        let hit: *mut AnyObject = msg_send![view, hitTest: local];
        let target = if hit.is_null() { view } else { hit };
        let _: () = msg_send![target, scrollWheel: event];
    }
}
