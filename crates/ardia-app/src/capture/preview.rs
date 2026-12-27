use std::sync::Arc;
use std::time::Duration;

use ardia_engine::{BrowserEngine, CaptureArea, CapturedImage, EngineError, EngineTabId, Reply};
use ardia_state::WindowId;
use ardia_ui::host_data::HostTopics;
use ardia_ui::window::capture::{CapturePage, CapturePreview, CaptureTo};
use base64::Engine as _;
use gpui::RenderImage;
use serde_json::{Value, json};

use super::full_page::OF_PAGES;
use super::{FAILED, FAILED_SYMBOL, NOT_CAPTURED, OF_VISIBLE_PAGES, PAGES, PageCapture as _};
use crate::coordinator::AppCoordinator;

const METRICS_DEADLINE: Duration = Duration::from_secs(2);
const PICTURE_DEADLINE: Duration = Duration::from_secs(20);
const WIDEST_PREVIEW: u32 = 1600;

#[derive(Clone)]
pub struct Ready {
    pub image: Arc<CapturedImage>,
    pub picture: Arc<RenderImage>,
}

pub struct Preview {
    pub attempt: u64,
    pub page: CapturePage,
    pub waits: bool,
    pub ready: Option<Ready>,
}

impl Preview {
    pub fn shown(&self) -> CapturePreview {
        match &self.ready {
            Some(ready) => CapturePreview::Ready {
                picture: Arc::clone(&ready.picture),
                size: (ready.image.width, ready.image.height),
            },
            None => CapturePreview::Taking,
        }
    }

    pub fn field(&self) -> &'static str {
        match self.page {
            CapturePage::Visible => OF_VISIBLE_PAGES,
            CapturePage::Whole => OF_PAGES,
        }
    }
}

fn png_of(pixels: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        pixels,
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )
    .ok()?;
    Some(png)
}

pub(crate) fn cut_out(picture: &RenderImage, area: CaptureArea) -> Option<CapturedImage> {
    let size = picture.size(0);
    let (across, down) = (size.width.0.max(0) as u32, size.height.0.max(0) as u32);
    let within = |at: f64, most: u32| at.round().clamp(0.0, f64::from(most)) as u32;
    let (left, top) = (within(area.x, across), within(area.y, down));
    let right = within(area.x + area.width, across);
    let bottom = within(area.y + area.height, down);
    if right <= left || bottom <= top {
        return None;
    }
    let bgra = picture.bgra8_bytes(0)?;
    let row = across as usize * 4;
    let mut pixels = Vec::with_capacity((right - left) as usize * (bottom - top) as usize * 4);
    for line in bgra
        .chunks_exact(row)
        .take(bottom as usize)
        .skip(top as usize)
    {
        for [blue, green, red, alpha] in line[left as usize * 4..right as usize * 4]
            .as_chunks::<4>()
            .0
        {
            pixels.extend_from_slice(&[*red, *green, *blue, *alpha]);
        }
    }
    let (width, height) = (right - left, bottom - top);
    Some(CapturedImage {
        width,
        height,
        png: png_of(&pixels, width, height)?,
        copied: false,
    })
}

pub(crate) fn cut_png(picture: &Arc<RenderImage>, area: CaptureArea) -> Reply<CapturedImage> {
    let picture = Arc::clone(picture);
    let (answer, reply) = Reply::channel();
    let started =
        crate::counted::thread_under("ardia-capture-cut", crate::counted::token(), move || {
            answer.send(
                cut_out(&picture, area)
                    .ok_or_else(|| EngineError::bad_argument("the area is outside the frame")),
            );
        });
    if let Err(problem) = started {
        log::debug!("the capture wasn't cut out: {problem}");
    }
    reply
}

pub(crate) fn copy_capture(app: &AppCoordinator, png: Vec<u8>) -> Reply<CapturedImage> {
    let reaches = PAGES.reaches_system_clipboard(app);
    let wants_bitmap = PAGES.wants_bitmap(app);
    let (made, picture) = Reply::channel();
    let started =
        crate::counted::thread_under("ardia-capture-copy", crate::counted::token(), move || {
            let turn = wants_bitmap.then(super::full_page::BitmapTurn::wait);
            made.send(Ok(super::full_page::with_bitmap(png, turn)));
        });
    if let Err(problem) = started {
        log::debug!("the capture wasn't made ready to copy: {problem}");
    }
    let (answer, reply) = Reply::channel();
    let me = app.weak();
    app.spawn(async move {
        let picture = picture.await;
        let Some(me) = me.upgrade() else {
            return;
        };
        let wanted = Arc::new(());
        let copied = match picture {
            Ok(picture) => {
                super::copy_png_here(&me, picture, reaches, Arc::downgrade(&wanted)).await
            }
            Err(problem) => Err(problem),
        };
        drop(wanted);
        answer.send(copied.and_then(|image| {
            if reaches && !image.copied {
                return Err(EngineError::bad_argument(
                    "the clipboard refused the picture",
                ));
            }
            Ok(image)
        }));
    });
    reply
}

fn whole_picture(picture: &RenderImage) -> CaptureArea {
    let size = picture.size(0);
    let (width, height) = (f64::from(size.width.0), f64::from(size.height.0));
    CaptureArea {
        x: 0.0,
        y: 0.0,
        width,
        height,
        points_width: width,
        points_height: height,
    }
}

fn read_page(png: Vec<u8>) -> Option<Ready> {
    let full = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = full.dimensions();
    let mut drawn = if width > WIDEST_PREVIEW {
        let tall = u64::from(height) * u64::from(WIDEST_PREVIEW) / u64::from(width);
        image::imageops::thumbnail(&full, WIDEST_PREVIEW, (tall as u32).max(1))
    } else {
        full
    };
    for pixel in drawn.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Ready {
        image: Arc::new(CapturedImage {
            width,
            height,
            png,
            copied: false,
        }),
        picture: Arc::new(RenderImage::new([image::Frame::new(drawn)])),
    })
}

async fn whole_page(engine: &dyn BrowserEngine, tab: EngineTabId) -> Option<String> {
    let metrics = engine
        .devtools_call(
            tab,
            "Page.getLayoutMetrics",
            Some(json!({})),
            METRICS_DEADLINE,
        )
        .await
        .ok()?;
    let (params, _) = super::full_page::screenshot_params(&metrics)?;
    let reply = engine
        .devtools_call(
            tab,
            "Page.captureScreenshot",
            Some(params),
            PICTURE_DEADLINE,
        )
        .await
        .ok()?;
    reply.get("data").and_then(Value::as_str).map(str::to_owned)
}

fn read_in_background(data: String) -> Reply<Option<Ready>> {
    let (answer, reply) = Reply::channel();
    let started = crate::counted::thread_under(
        "ardia-capture-preview",
        crate::counted::token(),
        move || {
            let png = base64::engine::general_purpose::STANDARD.decode(data.as_bytes());
            answer.send(Ok(png.ok().and_then(read_page)));
        },
    );
    if let Err(problem) = started {
        log::debug!("the page's preview wasn't read: {problem}");
    }
    reply
}

impl AppCoordinator {
    pub(crate) fn preview_capture_in(&self, window: &WindowId, page: CapturePage) {
        let Some((tab, attempt)) = self.bridge.lock().capture.begin_preview(window, page) else {
            return;
        };
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
        if page == CapturePage::Visible {
            self.preview_visible_in(window);
            return;
        }
        let engine = self.engine().zip(self.engine_tab(&tab));
        let me = self.weak();
        let window = window.clone();
        self.spawn(async move {
            let data = match engine {
                Some((engine, tab)) => whole_page(engine.as_ref(), tab).await,
                None => None,
            };
            let ready = match data {
                Some(data) => read_in_background(data).await.ok().flatten(),
                None => None,
            };
            if let Some(me) = me.upgrade() {
                me.capture_preview_arrived(&window, attempt, ready);
            }
        });
    }

    pub(super) fn preview_visible_in(&self, window: &WindowId) {
        let Some((attempt, picture)) = self.bridge.lock().capture.visible_to_preview(window) else {
            return;
        };
        let cut = cut_png(&picture, whole_picture(&picture));
        let me = self.weak();
        let window = window.clone();
        self.spawn(async move {
            let ready = cut.await.ok().map(|image| Ready {
                image: Arc::new(image),
                picture,
            });
            if let Some(me) = me.upgrade() {
                me.capture_preview_arrived(&window, attempt, ready);
            }
        });
    }

    fn capture_preview_arrived(&self, window: &WindowId, attempt: u64, ready: Option<Ready>) {
        let failed = ready.is_none();
        let Some(consent) = self
            .bridge
            .lock()
            .capture
            .preview_arrived(window, attempt, ready)
        else {
            return;
        };
        if failed {
            ardia_telemetry::counts::add_for(consent.as_ref(), FAILED, 1);
            self.capture_toast(window, NOT_CAPTURED.to_owned(), FAILED_SYMBOL, None);
        }
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
    }

    pub(crate) fn retake_capture_in(&self, window: &WindowId) {
        if !self.bridge.lock().capture.drop_preview(window) {
            return;
        }
        self.bridge.lock().capture.note_scroll(window);
        self.take_capture_frame(window);
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
    }

    pub(crate) fn deliver_preview_in(&self, window: &WindowId, to: CaptureTo) {
        let Some((ended, field, ready)) = self.bridge.lock().capture.end_previewing(window) else {
            return;
        };
        if let Some(frame) = ended.frame {
            PAGES.release_frame(self, frame);
        }
        self.signal.emit(HostTopics::PAGE | HostTopics::PICTURES);
        let source = self.capture_source(&ended.tab);
        let image = Arc::unwrap_or_clone(ready.image);
        let delivered = match to {
            CaptureTo::Clipboard => copy_capture(self, image.png),
            CaptureTo::File => Reply::ok(image),
        };
        self.finish_capture(window, source, ended.consent, delivered, field, to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> RenderImage {
        let pixels = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([x as u8, y as u8, 7, 255])
        });
        RenderImage::new([image::Frame::new(pixels)])
    }

    fn area(x: f64, y: f64, width: f64, height: f64) -> CaptureArea {
        CaptureArea {
            x,
            y,
            width,
            height,
            points_width: width,
            points_height: height,
        }
    }

    #[test]
    fn a_cut_holds_exactly_the_chosen_pixels_with_their_colors_in_order() {
        let cut = cut_out(&picture(10, 8), area(3.0, 2.0, 4.0, 5.0)).unwrap();
        assert_eq!((cut.width, cut.height), (4, 5));
        let read = image::load_from_memory(&cut.png).unwrap().into_rgba8();
        assert_eq!(read.dimensions(), (4, 5));
        assert_eq!(read.get_pixel(0, 0).0, [7, 2, 3, 255]);
        assert_eq!(read.get_pixel(3, 4).0, [7, 6, 6, 255]);
    }

    #[test]
    fn a_cut_past_the_frame_keeps_what_is_inside_it() {
        let cut = cut_out(&picture(10, 8), area(-3.0, 6.0, 40.0, 40.0)).unwrap();
        assert_eq!((cut.width, cut.height), (10, 2));
        assert!(cut_out(&picture(10, 8), area(10.0, 0.0, 5.0, 5.0)).is_none());
        assert!(cut_out(&picture(10, 8), area(2.0, 2.0, 0.0, 5.0)).is_none());
    }

    #[test]
    fn a_wide_page_is_previewed_smaller_but_delivered_whole() {
        let wide = WIDEST_PREVIEW * 2;
        let png = png_of(&vec![255; wide as usize * 30 * 4], wide, 30).unwrap();
        let ready = read_page(png.clone()).unwrap();
        assert_eq!((ready.image.width, ready.image.height), (wide, 30));
        assert_eq!(ready.image.png, png);
        let drawn = ready.picture.size(0);
        assert_eq!((drawn.width.0, drawn.height.0), (WIDEST_PREVIEW as i32, 15));
        assert!(read_page(b"not a png".to_vec()).is_none());
    }
}
