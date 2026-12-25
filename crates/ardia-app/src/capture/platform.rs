use std::sync::Arc;
use std::time::Duration;

use ardia_engine::{BrowserEngine, CaptureArea, CapturedImage, EngineTabId, Reply};
use ardia_state::TabId;
use ardia_ui::host::CaptureWheel;

mod devtools_frames;

use crate::capture::{FrameReply, PageCapture, copy_png_here, desktop_copy_reaches_clipboard};
use crate::coordinator::{AppCoordinator, ShellEffect};
use devtools_frames::Frames;

pub(crate) static PAGES: AppCopies = AppCopies {
    frames: Frames::new(),
};

const SCROLL_DEADLINE: Duration = Duration::from_secs(1);

pub(crate) struct AppCopies {
    frames: Frames,
}

impl PageCapture for AppCopies {
    fn takes_frames(&self) -> bool {
        true
    }

    fn begin_copy(&self, _: &dyn BrowserEngine, _: EngineTabId, _: u64) -> bool {
        true
    }

    fn copy_is_live(&self, _: &dyn BrowserEngine, _: u64) -> bool {
        true
    }

    fn copy_image(
        &self,
        app: &AppCoordinator,
        png: Vec<u8>,
        _: (f64, f64),
        _: u64,
    ) -> Reply<CapturedImage> {
        copy_png_here(app, png, self.reaches_system_clipboard(app))
    }

    fn reaches_system_clipboard(&self, app: &AppCoordinator) -> bool {
        desktop_copy_reaches_clipboard(app.hidden_instance(), crate::boot::native_wayland_host())
    }

    fn scroll_page(&self, app: &AppCoordinator, tab: &TabId, wheel: CaptureWheel) {
        let (Some(engine), Some(engine_tab)) = (app.engine(), app.engine_tab(tab)) else {
            return;
        };
        let zoom = app.zoom_of(tab) as f32;
        let reply = engine.devtools_call(
            engine_tab,
            "Input.dispatchMouseEvent",
            Some(serde_json::json!({
                "type": "mouseWheel",
                "x": wheel.point.0 / zoom,
                "y": wheel.point.1 / zoom,
                "deltaX": wheel.scrolls.0,
                "deltaY": wheel.scrolls.1,
            })),
            SCROLL_DEADLINE,
        );
        app.spawn(async move { drop(reply.await) });
    }

    fn take_frame(
        &'static self,
        engine: Arc<dyn BrowserEngine>,
        tab: EngineTabId,
        zoom: f64,
    ) -> FrameReply {
        Box::pin(self.frames.take(engine, tab, zoom))
    }

    fn copy_frame(
        &self,
        _: &dyn BrowserEngine,
        frame: u64,
        area: CaptureArea,
    ) -> Reply<CapturedImage> {
        self.frames.copy(frame, area)
    }

    fn release_frame(&self, _: &dyn BrowserEngine, frame: u64) {
        self.frames.release(frame);
    }

    fn put_on_clipboard(&self, app: &AppCoordinator, image: &CapturedImage) {
        if self.reaches_system_clipboard(app) {
            app.effect(ShellEffect::CopyImage(image.png.clone()));
        }
    }
}
