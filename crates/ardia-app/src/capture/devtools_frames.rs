use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ardia_engine::{
    BrowserEngine, CaptureArea, CaptureFrame, CapturedImage, EngineError, EngineTabId, Reply,
};
use base64::Engine as _;
use parking_lot::Mutex;
use serde_json::{Value, json};

const RATIO_DEADLINE: Duration = Duration::from_secs(2);
const PICTURE_DEADLINE: Duration = Duration::from_secs(10);
const BYTES: usize = 4;

struct Kept {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

pub(crate) struct Frames {
    kept: Mutex<BTreeMap<u64, Arc<Kept>>>,
    last: AtomicU64,
}

impl Frames {
    pub(crate) const fn new() -> Frames {
        Frames {
            kept: Mutex::new(BTreeMap::new()),
            last: AtomicU64::new(0),
        }
    }

    pub(crate) async fn take(
        &'static self,
        engine: Arc<dyn BrowserEngine>,
        tab: EngineTabId,
        zoom: f64,
    ) -> Option<CaptureFrame> {
        let ratio = engine
            .devtools_call(
                tab,
                "Runtime.evaluate",
                Some(json!({ "expression": "devicePixelRatio", "returnByValue": true })),
                RATIO_DEADLINE,
            )
            .await
            .ok()?;
        let ratio = ratio.pointer("/result/value").and_then(Value::as_f64);
        let shot = engine
            .devtools_call(
                tab,
                "Page.captureScreenshot",
                Some(json!({ "format": "png", "fromSurface": true, "optimizeForSpeed": true })),
                PICTURE_DEADLINE,
            )
            .await
            .ok()?;
        let data = shot.get("data")?.as_str()?.to_owned();
        let (answer, decoded) = futures::channel::oneshot::channel();
        crate::counted::utility_under("ardia-capture-frame", crate::counted::token(), move || {
            let _ = answer.send(decode(&data));
        })
        .ok()?;
        let picture = decoded.await.ok().flatten()?;
        Some(self.keep(picture, pixels_per_point(ratio, zoom)))
    }

    fn keep(&self, picture: Kept, per_point: f64) -> CaptureFrame {
        let frame = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        let mut bgra = picture.rgba.clone();
        for pixel in bgra.as_chunks_mut::<BYTES>().0 {
            pixel.swap(0, 2);
        }
        let taken = CaptureFrame {
            frame,
            width: picture.width,
            height: picture.height,
            points_width: f64::from(picture.width) / per_point,
            points_height: f64::from(picture.height) / per_point,
            bgra,
        };
        self.kept.lock().insert(frame, Arc::new(picture));
        taken
    }

    pub(crate) fn copy(&self, frame: u64, area: CaptureArea) -> Reply<CapturedImage> {
        let Some(kept) = self.kept.lock().get(&frame).cloned() else {
            return Reply::err(EngineError::BadReply("the capture's frame is gone".into()));
        };
        let (answer, reply) = Reply::channel();
        let started = crate::counted::utility_under(
            "ardia-capture-copy",
            crate::counted::token(),
            move || {
                answer.send(cut(&kept, area));
            },
        );
        match started {
            Ok(_) => reply,
            Err(problem) => Reply::err(EngineError::failed(problem.to_string())),
        }
    }

    pub(crate) fn release(&self, frame: u64) {
        self.kept.lock().remove(&frame);
    }
}

fn pixels_per_point(ratio: Option<f64>, zoom: f64) -> f64 {
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    let exact = ratio
        .filter(|ratio| ratio.is_finite() && *ratio > 0.0)
        .unwrap_or(zoom)
        / zoom;
    let whole = (exact * 100.0).round() / 100.0;
    if whole > 0.0 && (exact - whole).abs() < 0.002 {
        whole
    } else {
        exact
    }
}

fn decode(data: &str) -> Option<Kept> {
    let png = base64::engine::general_purpose::STANDARD
        .decode(data.as_bytes())
        .ok()?;
    let picture = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = picture.dimensions();
    (width > 0 && height > 0).then(|| Kept {
        width,
        height,
        rgba: picture.into_raw(),
    })
}

fn span(from: f64, length: f64, limit: u32) -> Option<(usize, usize)> {
    let limit = f64::from(limit);
    let start = from.round().clamp(0.0, limit);
    let end = (from + length).round().clamp(0.0, limit);
    (end > start).then_some((start as usize, (end - start) as usize))
}

fn cut(kept: &Kept, area: CaptureArea) -> Result<CapturedImage, EngineError> {
    let nothing = || EngineError::bad_argument("the capture has no pixels");
    let (left, width) = span(area.x, area.width, kept.width).ok_or_else(nothing)?;
    let (top, height) = span(area.y, area.height, kept.height).ok_or_else(nothing)?;
    let stride = kept.width as usize * BYTES;
    let mut pixels = Vec::with_capacity(width * height * BYTES);
    for row in kept.rgba.chunks_exact(stride).skip(top).take(height) {
        pixels.extend_from_slice(&row[left * BYTES..(left + width) * BYTES]);
    }
    let mut png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(&mut png),
        &pixels,
        width as u32,
        height as u32,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|problem| EngineError::failed(problem.to_string()))?;
    Ok(CapturedImage {
        width: width as u32,
        height: height as u32,
        png,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    static FRAMES: Frames = Frames::new();

    fn picture(width: u32, height: u32) -> Kept {
        Kept {
            width,
            height,
            rgba: (0..width * height)
                .flat_map(|n| [n as u8, 100, 200, 255])
                .collect(),
        }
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
    fn a_kept_frame_is_shown_in_points_and_copied_in_its_own_pixels() {
        let taken = FRAMES.keep(picture(5, 4), 1.25);
        assert!(taken.is_whole());
        assert_eq!((taken.points_width, taken.points_height), (4.0, 3.2));
        assert_eq!(&taken.bgra[4..8], [200, 100, 1, 255]);
        let copied = FRAMES
            .copy(taken.frame, area(1.0, 2.0, 3.0, 9.0))
            .block()
            .expect("copied");
        assert_eq!((copied.width, copied.height), (3, 2));
        let back = decode(&base64::engine::general_purpose::STANDARD.encode(&copied.png)).unwrap();
        assert_eq!(&back.rgba[..4], [11, 100, 200, 255]);
        assert_eq!(&back.rgba[12..16], [16, 100, 200, 255]);
        FRAMES.release(taken.frame);
        assert!(
            FRAMES
                .copy(taken.frame, area(0.0, 0.0, 1.0, 1.0))
                .block()
                .is_err()
        );
    }

    #[test]
    fn an_area_off_the_picture_is_refused() {
        let kept = picture(4, 4);
        assert!(cut(&kept, area(9.0, 0.0, 2.0, 2.0)).is_err());
        assert!(cut(&kept, area(0.0, 0.0, 0.0, 2.0)).is_err());
        assert_eq!(cut(&kept, area(-2.0, -2.0, 4.0, 4.0)).unwrap().width, 2);
    }

    #[test]
    fn points_ignore_the_page_zoom_and_settle_on_the_screen_scale() {
        assert_eq!(pixels_per_point(Some(1.375), 1.1), 1.25);
        assert_eq!(pixels_per_point(Some(1.499_9), 1.0), 1.5);
        assert_eq!(pixels_per_point(Some(1.0), 0.5), 2.0);
        assert_eq!(pixels_per_point(None, 1.0), 1.0);
        assert_eq!(pixels_per_point(Some(f64::NAN), 0.0), 1.0);
    }
}
