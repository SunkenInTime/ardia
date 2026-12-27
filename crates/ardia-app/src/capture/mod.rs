pub(crate) mod full_page;
mod lookup;
pub(crate) mod preview;
pub(crate) mod save;
mod sessions;
mod visible_page;

use crate::platform::capture::PAGES;

use std::sync::{Arc, Weak};
use std::time::Duration;

use ardia_engine::{BrowserEngine, CaptureArea, CaptureFrame, CapturedImage, Reply, Responder};
use ardia_state::windows::ToastKind;
use ardia_state::{Action, TabId, WindowId};
use ardia_ui::host_data::HostTopics;
use ardia_ui::window::capture::{CaptureCommand, CaptureRect, CaptureShown, CaptureTo};
use gpui::RenderImage;

pub use save::{SAVE_FAILED, SAVED_TITLE, capture_file_name};
pub use sessions::{Captures, pixel_area};

use crate::coordinator::AppCoordinator;

pub const STARTED: &str = "captures_started";
pub const OF_AREAS: &str = "captures_of_areas";
pub const OF_BLOCKS: &str = "captures_of_blocks";
pub const OF_VISIBLE_PAGES: &str = "captures_of_visible_pages";
pub const CANCELLED: &str = "captures_cancelled";
pub const FAILED: &str = "captures_failed";
pub const SAVED: &str = "captures_saved";
pub const COPIED: &str = "Capture copied";
pub const KEPT: &str = "Captured, not copied";
pub const NOT_CAPTURED: &str = "Couldn't capture the page";
pub const NOT_COPIED: &str = "Couldn't copy the capture";
pub const COPIED_SYMBOL: &str = "camera.viewfinder";
pub const FAILED_SYMBOL: &str = "exclamationmark.triangle";
const SETTLED_SCROLL: Duration = Duration::from_millis(150);

struct Cut {
    taken: Option<(u64, Arc<RenderImage>)>,
    area: Option<CaptureArea>,
}

pub(crate) trait PageCapture: Sync {
    fn take_frame(
        &self,
        app: &AppCoordinator,
        tab: ardia_engine::EngineTabId,
        job: u64,
    ) -> Reply<Option<CaptureFrame>>;
    fn cut_frame(
        &self,
        app: &AppCoordinator,
        frame: u64,
        picture: &Arc<RenderImage>,
        area: CaptureArea,
        to: CaptureTo,
    ) -> Reply<CapturedImage>;
    fn release_frame(&self, app: &AppCoordinator, frame: u64) {
        let _ = (app, frame);
    }
    fn begin_copy(
        &self,
        engine: &dyn BrowserEngine,
        tab: ardia_engine::EngineTabId,
        job: u64,
    ) -> bool;
    fn copy_is_live(&self, engine: &dyn BrowserEngine, job: u64) -> bool;
    fn wants_bitmap(&self, app: &AppCoordinator) -> bool;
    fn copy_image(
        &self,
        app: &AppCoordinator,
        picture: PagePicture,
        points: (f64, f64),
        job: u64,
        wanted: Weak<()>,
    ) -> Reply<CapturedImage>;
    fn reaches_system_clipboard(&self, app: &AppCoordinator) -> bool;
    fn forward_scroll(&self, app: &AppCoordinator, tab: &TabId, at: (f32, f32), delta: (f32, f32));
}

pub fn desktop_copy_reaches_clipboard(hidden: bool, native_wayland_host: bool) -> bool {
    !hidden && !native_wayland_host
}

pub fn captures_page(url: &str) -> bool {
    !url.is_empty() && !ardia_ui::pages::is_internal(url)
}

pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if png.get(..8)? != SIGNATURE || png.get(12..16)? != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(png.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(png.get(20..24)?.try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

pub struct PagePicture {
    pub png: Vec<u8>,
    pub bitmap: Option<full_page::PageBitmap>,
}

#[derive(Debug)]
pub struct ImageCopy {
    pub(crate) image: CapturedImage,
    pub(crate) bitmap: Option<full_page::PageBitmap>,
    pub(crate) wanted: Weak<()>,
    pub(crate) answer: Responder<CapturedImage>,
}

impl PartialEq for ImageCopy {
    fn eq(&self, other: &Self) -> bool {
        self.image == other.image && self.bitmap == other.bitmap
    }
}

impl ImageCopy {
    pub(crate) fn write(mut self, write: impl FnOnce(gpui::ClipboardItem) -> bool) {
        if self.wanted.strong_count() == 0 {
            return;
        }
        let (bitmap, _turn) = self.bitmap.map(|made| (made.image, made.turn)).unzip();
        let png = full_page::room_for(self.image.png.len());
        self.image.copied = png.is_ok_and(|mut png| {
            png.extend_from_slice(&self.image.png);
            let png = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
            write(gpui::ClipboardItem {
                entries: std::iter::once(png)
                    .chain(bitmap)
                    .map(gpui::ClipboardEntry::Image)
                    .collect(),
            })
        });
        self.answer.send(Ok(self.image));
    }
}

pub fn copy_png_here(
    app: &AppCoordinator,
    PagePicture { png, bitmap }: PagePicture,
    reaches_clipboard: bool,
    wanted: Weak<()>,
) -> Reply<CapturedImage> {
    let Some((width, height)) = png_size(&png) else {
        return Reply::err(ardia_engine::EngineError::bad_argument(
            "the captured page isn't a PNG",
        ));
    };
    let image = CapturedImage {
        width,
        height,
        png,
        copied: false,
    };
    if reaches_clipboard {
        let (answer, reply) = Reply::channel();
        app.effect(crate::coordinator::ShellEffect::CopyImage(ImageCopy {
            image,
            bitmap,
            wanted,
            answer,
        }));
        reply
    } else {
        log::info!("the capture stays in this instance: its copy can't reach the system clipboard");
        Reply::ok(image)
    }
}

pub(crate) fn copied_message(reaches_clipboard: bool) -> &'static str {
    if reaches_clipboard { COPIED } else { KEPT }
}

pub(crate) fn picture_of(frame: CaptureFrame) -> Option<sessions::Taken> {
    let pixels = (frame.width, frame.height);
    let points = (frame.points_width as f32, frame.points_height as f32);
    let buffer = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)?;
    let picture = Arc::new(RenderImage::new([image::Frame::new(buffer)]));
    Some((picture, pixels, points, frame.frame))
}

impl AppCoordinator {
    pub(crate) fn hidden_instance(&self) -> bool {
        self.config.background || crate::screen_capture::background()
    }

    pub(crate) fn capture_command_in(&self, command: CaptureCommand) {
        match command {
            CaptureCommand::End(window) => self.end_capture_in(&window),
            CaptureCommand::Scrolled { window, at, delta } => {
                self.capture_scrolled_in(&window, at, delta);
            }
            CaptureCommand::Refresh(window) => self.release_held_capture(&window),
            CaptureCommand::Hold { window, held: true } => {
                self.bridge.lock().capture.hold(&window, true);
            }
            CaptureCommand::Hold {
                window,
                held: false,
            } => self.release_held_capture(&window),
            CaptureCommand::Lookup { window, ask, point } => {
                self.capture_lookup_in(&window, ask, point);
            }
            CaptureCommand::Preview { window, page } => self.preview_capture_in(&window, page),
            CaptureCommand::Retake(window) => self.retake_capture_in(&window),
            CaptureCommand::Deliver { window, to } => self.deliver_preview_in(&window, to),
        }
    }

    pub(crate) fn copy_block_in(&self, window: &WindowId, shown: u64, block: CaptureRect) -> bool {
        self.copy_shown_capture_in(window, shown, block, OF_BLOCKS, CaptureTo::Clipboard)
    }

    pub(crate) fn capture_shown_in(&self, window: &WindowId) -> Option<CaptureShown> {
        self.bridge.lock().capture.shown(window)
    }

    pub(crate) fn start_capture_in(&self, window: &WindowId, tab: &TabId) -> bool {
        let state = self.store.snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return false;
        };
        if !captures_page(&listed.url)
            || self.engine_tab(tab).is_none()
            || self.bridge.lock().capture.pages.is_running(tab)
        {
            return false;
        }
        let consent = crate::counted::token();
        if !self
            .bridge
            .lock()
            .capture
            .begin(window, tab, consent.clone())
        {
            return false;
        }
        ardia_telemetry::counts::add_for(consent.as_ref(), STARTED, 1);
        self.dismiss_capture_toast(window);
        self.take_capture_frame(window);
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
        true
    }

    fn release_held_capture(&self, window: &WindowId) {
        self.bridge.lock().capture.hold(window, false);
        self.take_capture_frame(window);
    }

    fn take_capture_frame(&self, window: &WindowId) {
        let Some((tab, attempt)) = self.bridge.lock().capture.ask_frame(window) else {
            return;
        };
        let Some(engine_tab) = self.engine_tab(&tab) else {
            self.capture_frame_arrived(window.clone(), attempt, None);
            return;
        };
        let reply = PAGES.take_frame(self, engine_tab, attempt);
        let me = self.weak();
        let window = window.clone();
        self.spawn(async move {
            let frame = reply.await.ok().flatten();
            if let Some(me) = me.upgrade() {
                me.capture_frame_arrived(window, attempt, frame);
            }
        });
    }

    fn capture_frame_arrived(&self, window: WindowId, attempt: u64, frame: Option<CaptureFrame>) {
        let kept = frame.as_ref().map(|frame| frame.frame);
        let taken = frame.and_then(picture_of);
        let unreadable = kept.filter(|_| taken.is_none());
        let mut outcome = self
            .bridge
            .lock()
            .capture
            .frame_arrived(&window, attempt, taken);
        outcome.released.extend(unreadable);
        for frame in &outcome.released {
            PAGES.release_frame(self, *frame);
        }
        if let Some(consent) = outcome.failed {
            ardia_telemetry::counts::add_for(consent.as_ref(), FAILED, 1);
            self.capture_toast(&window, NOT_CAPTURED.to_owned(), FAILED_SYMBOL, None);
        }
        if outcome.again {
            self.take_capture_frame(&window);
        }
        self.preview_visible_in(&window);
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
    }

    pub(crate) fn end_capture_in(&self, window: &WindowId) {
        let Some(ended) = self.bridge.lock().capture.end(window) else {
            return;
        };
        ardia_telemetry::counts::add_for(ended.consent.as_ref(), CANCELLED, 1);
        if let Some(frame) = ended.frame {
            PAGES.release_frame(self, frame);
        }
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
    }

    pub(crate) fn copy_shown_capture_in(
        &self,
        window: &WindowId,
        shown: u64,
        rect: CaptureRect,
        copied_field: &'static str,
        to: CaptureTo,
    ) -> bool {
        let Some(ended) = self.bridge.lock().capture.end_showing(window, shown) else {
            return false;
        };
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
        let area = ended.area(rect);
        let source = self.capture_source(&ended.tab);
        self.copy_capture_frame(
            window,
            source,
            ended.consent,
            Cut {
                taken: ended.frame.zip(ended.picture),
                area,
            },
            copied_field,
            to,
        );
        true
    }

    fn copy_capture_frame(
        &self,
        window: &WindowId,
        source: Option<save::CaptureSource>,
        consent: crate::counted::Token,
        Cut { taken, area }: Cut,
        copied_field: &'static str,
        to: CaptureTo,
    ) {
        let (Some((frame, picture)), Some(area)) = (taken.clone(), area) else {
            if let Some((frame, _)) = taken {
                PAGES.release_frame(self, frame);
            }
            ardia_telemetry::counts::add_for(consent.as_ref(), FAILED, 1);
            self.capture_toast(window, NOT_CAPTURED.to_owned(), FAILED_SYMBOL, None);
            return;
        };
        let cut = PAGES.cut_frame(self, frame, &picture, area, to);
        let me = self.weak();
        let (released, reply) = Reply::channel();
        self.spawn(async move {
            let image = cut.await;
            if let Some(me) = me.upgrade() {
                PAGES.release_frame(&me, frame);
            }
            released.send(image);
        });
        self.finish_capture(window, source, consent, reply, copied_field, to);
    }

    fn finish_capture(
        &self,
        window: &WindowId,
        source: Option<save::CaptureSource>,
        consent: crate::counted::Token,
        image: Reply<CapturedImage>,
        copied_field: &'static str,
        to: CaptureTo,
    ) {
        let me = self.weak();
        let window = window.clone();
        self.spawn(async move {
            let copied = image.await;
            let Some(me) = me.upgrade() else {
                return;
            };
            match copied {
                Ok(image) => {
                    ardia_telemetry::counts::add_for(consent.as_ref(), copied_field, 1);
                    let save = me.keep_capture(&window, source, image.png);
                    if to == CaptureTo::File {
                        if !save.is_some_and(|save| me.capture_toast_command(&save)) {
                            me.capture_toast(&window, SAVE_FAILED.to_owned(), FAILED_SYMBOL, None);
                        }
                        return;
                    }
                    let copied = copied_message(PAGES.reaches_system_clipboard(&me));
                    me.capture_toast(
                        &window,
                        format!("{copied}\n{} × {}", image.width, image.height),
                        COPIED_SYMBOL,
                        save,
                    );
                }
                Err(problem) => {
                    log::debug!("the capture wasn't copied: {problem}");
                    ardia_telemetry::counts::add_for(consent.as_ref(), FAILED, 1);
                    me.capture_toast(&window, NOT_CAPTURED.to_owned(), FAILED_SYMBOL, None);
                }
            }
        });
    }

    pub(crate) fn capture_scrolled_in(&self, window: &WindowId, at: (f32, f32), delta: (f32, f32)) {
        let Some(tab) = self.bridge.lock().capture.tab_of(window) else {
            return;
        };
        PAGES.forward_scroll(self, &tab, at, delta);
        let settle = self.bridge.lock().capture.note_scroll(window);
        self.take_capture_frame(window);
        let window = window.clone();
        self.later_under(
            "ardia-capture-settle",
            crate::counted::token(),
            SETTLED_SCROLL,
            move |me| {
                if me.bridge.lock().capture.is_latest_scroll(&window, settle) {
                    me.take_capture_frame(&window);
                }
            },
        );
    }

    pub(crate) fn capture_document_committed(&self, tab: &TabId) {
        self.end_captures_of_tab(tab);
    }

    pub(crate) fn end_captures_of_tab(&self, tab: &TabId) {
        self.drop_full_page(tab);
        let windows = self.bridge.lock().capture.windows_of(tab);
        for window in windows {
            self.end_capture_in(&window);
        }
    }

    pub(crate) fn capture_toast(
        &self,
        window: &WindowId,
        message: String,
        symbol: &str,
        action: Option<String>,
    ) {
        let now = ardia_state::store::now_ms();
        let mut toast =
            ardia_ui::popovers::toast::toast(message, ToastKind::Info, action.as_deref(), now);
        toast.icon = Some(symbol.to_owned());
        self.bridge
            .lock()
            .capture
            .told
            .insert(window.clone(), toast.id);
        let _ = self.dispatch_quietly(Action::PushToast {
            window: window.clone(),
            toast,
        });
    }

    fn dismiss_capture_toast(&self, window: &WindowId) {
        let told = self.bridge.lock().capture.told.remove(window);
        if let Some(id) = told {
            let _ = self.dispatch_quietly(Action::DismissToast {
                window: window.clone(),
                id,
            });
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use ardia_state::WindowId;

    pub(crate) static ONE_BITMAP: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    pub(crate) fn change_header(png: &mut [u8], at: usize, bytes: &[u8]) {
        png[at..at + bytes.len()].copy_from_slice(bytes);
        let mut sum = flate2::Crc::new();
        sum.update(&png[12..29]);
        png[29..33].copy_from_slice(&sum.sum().to_be_bytes());
    }

    pub(crate) fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut png),
            &vec![0u8; (width * height * 4) as usize],
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .expect("encoded");
        png
    }

    #[test]
    fn a_hidden_instance_keeps_its_page_capture_off_the_system_clipboard() {
        use crate::coordinator::ShellEffect;
        let world = World::new(1);
        let _ = world.app.take_effects();
        let png = png_of(4, 3);
        let running = Arc::new(());
        let copy = |png: &[u8], reaches: bool| {
            let png = png.to_vec();
            super::copy_png_here(
                &world.app,
                super::PagePicture { png, bitmap: None },
                reaches,
                Arc::downgrade(&running),
            )
        };
        let kept = copy(&png, false).block().expect("kept in the instance");
        assert_eq!((kept.width, kept.height, kept.copied), (4, 3, false));
        assert!(
            !world
                .app
                .take_effects()
                .iter()
                .any(|effect| matches!(effect, ShellEffect::CopyImage(_))),
            "a hidden instance never writes the system clipboard"
        );
        for written in [true, false] {
            let mut reply = copy(&png, true);
            assert!(reply.try_take().is_none(), "it waits for the clipboard");
            let mut effects = world.app.take_effects();
            let Some(ShellEffect::CopyImage(copy)) = effects.pop() else {
                panic!("a visible instance copies the capture");
            };
            assert!(effects.is_empty());
            copy.write(|_| written);
            let image = reply.block().expect("answered");
            assert_eq!((image.width, image.height), (4, 3));
            assert_eq!((image.copied, &image.png), (written, &png));
        }
        assert!(copy(b"GIF89a", false).block().is_err());
        assert!(world.app.take_effects().is_empty());
    }

    #[test]
    fn a_desktop_copy_reaches_the_clipboard_only_from_a_visible_instance_off_hosted_wayland() {
        assert!(super::desktop_copy_reaches_clipboard(false, false));
        assert!(!super::desktop_copy_reaches_clipboard(true, false));
        assert!(!super::desktop_copy_reaches_clipboard(false, true));
        assert!(!super::desktop_copy_reaches_clipboard(true, true));
        assert_eq!(super::copied_message(true), super::COPIED);
        assert_eq!(super::copied_message(false), super::KEPT);
    }

    #[test]
    fn png_sizes_come_from_the_header_and_anything_else_is_refused() {
        let mut png = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut png),
            &[0u8; 3 * 2 * 4],
            3,
            2,
            image::ExtendedColorType::Rgba8,
        )
        .expect("encoded");
        assert_eq!(super::png_size(&png), Some((3, 2)));
        assert_eq!(super::png_size(&png[..20]), None);
        assert_eq!(super::png_size(b"GIF89a"), None);
        let mut zero = png.clone();
        zero[16..20].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(super::png_size(&zero), None);
        let mut renamed = png;
        renamed[12..16].copy_from_slice(b"IDAT");
        assert_eq!(super::png_size(&renamed), None);
    }

    #[test]
    fn every_page_capture_needs_a_web_page() {
        for url in ["", "ardia://history", "ardia://newtab"] {
            assert!(!super::captures_page(url));
        }
        assert!(super::captures_page("https://example.com/"));
    }

    use crate::tab_lifecycle::tests::World;

    #[test]
    fn a_new_capture_clears_the_message_of_the_last_one() {
        let world = World::new(1);
        let window = world.app.store().snapshot().window_order[0].clone();
        let shown = || {
            world.app.store().snapshot().windows[&window]
                .chrome
                .toasts
                .len()
        };
        let before = shown();
        world.app.capture_toast(
            &window,
            super::COPIED.to_owned(),
            super::COPIED_SYMBOL,
            None,
        );
        assert_eq!(shown(), before + 1);
        world.app.dismiss_capture_toast(&window);
        assert_eq!(shown(), before);
        world.app.dismiss_capture_toast(&window);
        assert_eq!(shown(), before);
    }

    #[test]
    fn a_closed_window_or_an_unbound_tab_ends_its_capture() {
        let world = World::new(1);
        let window = world.app.store().snapshot().window_order[0].clone();
        let other = WindowId::new("capture-other");
        let hidden = world.hidden[0].clone();
        assert!(
            world
                .app
                .bridge
                .lock()
                .capture
                .begin(&window, &world.front, None)
        );
        assert!(world.app.bridge.lock().capture.begin(&other, &hidden, None));
        world.app.unbind_tab(&hidden);
        assert!(world.app.capture_shown_in(&other).is_none());
        assert!(world.app.capture_shown_in(&window).is_some());
        world.app.forget_closed_window(&window);
        assert!(world.app.capture_shown_in(&window).is_none());
        let began = world
            .app
            .bridge
            .lock()
            .capture
            .pages
            .begin(&hidden, &window, None, None);
        assert!(began.is_some());
        world.app.unbind_tab(&hidden);
        assert!(!world.app.bridge.lock().capture.pages.is_running(&hidden));
    }
}
