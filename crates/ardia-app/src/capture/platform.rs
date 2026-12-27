use std::sync::{Arc, Weak};
use std::time::Duration;

use ardia_engine::{
    BrowserEngine, CaptureArea, CaptureFrame, CapturedImage, EngineError, EngineTabId, Reply,
};
use ardia_state::TabId;
use ardia_ui::window::capture::CaptureTo;
use base64::Engine as _;
use gpui::RenderImage;
use serde_json::{Value, json};

use crate::capture::preview::cut_png;
use crate::capture::{PageCapture, PagePicture, copy_png_here, desktop_copy_reaches_clipboard};
use crate::coordinator::AppCoordinator;

pub(crate) static PAGES: AppCopies = AppCopies;

pub(crate) struct AppCopies;

const FRAME_DEADLINE: Duration = Duration::from_secs(5);
const SCROLL_DEADLINE: Duration = Duration::from_secs(1);
const SCALES: std::ops::RangeInclusive<f64> = 0.25..=16.0;

pub(crate) fn screen_scale(metrics: &Value) -> Option<f64> {
    let number = |at: &str| metrics.pointer(at).and_then(Value::as_f64);
    let css = number("/cssVisualViewport/clientWidth")?;
    let zoom = number("/cssVisualViewport/zoom")?;
    let scale = number("/visualViewport/clientWidth")? / (css * zoom);
    SCALES.contains(&scale).then_some(scale)
}

pub(crate) fn frame_of(png: &[u8], scale: f64, job: u64) -> Option<CaptureFrame> {
    let mut pixels = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let (width, height) = pixels.dimensions();
    Some(CaptureFrame {
        frame: job,
        width,
        height,
        points_width: f64::from(width) / scale,
        points_height: f64::from(height) / scale,
        bgra: pixels.into_raw(),
    })
}

fn wheel_over_page(at: (f32, f32), delta: (f32, f32), zoom: f64) -> Value {
    let on_page = |points: f32| f64::from(points) / zoom;
    json!({
        "type": "mouseWheel",
        "x": on_page(at.0),
        "y": on_page(at.1),
        "deltaX": on_page(-delta.0),
        "deltaY": on_page(-delta.1),
    })
}

impl PageCapture for AppCopies {
    fn take_frame(
        &self,
        app: &AppCoordinator,
        tab: EngineTabId,
        job: u64,
    ) -> Reply<Option<CaptureFrame>> {
        let Some(engine) = app.engine() else {
            return Reply::err(EngineError::Unsupported("capture pages without an engine"));
        };
        let metrics = engine.devtools_call(
            tab,
            "Page.getLayoutMetrics",
            Some(json!({})),
            FRAME_DEADLINE,
        );
        let picture = engine.devtools_call(
            tab,
            "Page.captureScreenshot",
            Some(json!({ "format": "png", "fromSurface": true, "optimizeForSpeed": true })),
            FRAME_DEADLINE,
        );
        let (answer, reply) = Reply::channel();
        let consent = crate::counted::token();
        app.spawn(async move {
            let scale = metrics.await.ok().as_ref().and_then(screen_scale);
            let data = picture
                .await
                .ok()
                .and_then(|reply| reply.get("data").and_then(Value::as_str).map(str::to_owned));
            let (Some(scale), Some(data)) = (scale, data) else {
                answer.send(Ok(None));
                return;
            };
            let started = crate::counted::thread_under("ardia-capture-frame", consent, move || {
                let png = base64::engine::general_purpose::STANDARD.decode(data.as_bytes());
                answer.send(Ok(png.ok().and_then(|png| frame_of(&png, scale, job))));
            });
            if let Err(problem) = started {
                log::debug!("the page's frame wasn't read: {problem}");
            }
        });
        reply
    }

    fn cut_frame(
        &self,
        app: &AppCoordinator,
        _: u64,
        picture: &Arc<RenderImage>,
        area: CaptureArea,
        to: CaptureTo,
    ) -> Reply<CapturedImage> {
        let cut = cut_png(picture, area);
        let (answer, reply) = Reply::channel();
        let me = app.weak();
        app.spawn(async move {
            let image = match (cut.await, me.upgrade()) {
                (Ok(image), Some(me)) if to == CaptureTo::Clipboard => {
                    copy_png_here(&me, image.png, PAGES.reaches_system_clipboard(&me)).await
                }
                (image, _) => image,
            };
            answer.send(image);
        });
        reply
    }

    fn begin_copy(&self, _: &dyn BrowserEngine, _: EngineTabId, _: u64) -> bool {
        true
    }

    fn copy_is_live(&self, _: &dyn BrowserEngine, _: u64) -> bool {
        true
    }

    fn wants_bitmap(&self, app: &AppCoordinator) -> bool {
        ardia_platform::OsKind::current().is_windows() && self.reaches_system_clipboard(app)
    }

    fn copy_image(
        &self,
        app: &AppCoordinator,
        picture: PagePicture,
        _: (f64, f64),
        _: u64,
        wanted: Weak<()>,
    ) -> Reply<CapturedImage> {
        copy_png_here(app, picture, self.reaches_system_clipboard(app), wanted)
    }

    fn reaches_system_clipboard(&self, app: &AppCoordinator) -> bool {
        desktop_copy_reaches_clipboard(app.hidden_instance(), crate::boot::native_wayland_host())
    }

    fn forward_scroll(&self, app: &AppCoordinator, tab: &TabId, at: (f32, f32), delta: (f32, f32)) {
        let zoom = app
            .store()
            .snapshot()
            .tab(tab.as_str())
            .map_or(1.0, |listed| listed.zoom);
        let (Some(engine), Some(tab)) = (app.engine(), app.engine_tab(tab)) else {
            return;
        };
        let scrolled = engine.devtools_call(
            tab,
            "Input.dispatchMouseEvent",
            Some(wheel_over_page(at, delta, zoom)),
            SCROLL_DEADLINE,
        );
        app.spawn(async move {
            if let Err(problem) = scrolled.await {
                log::debug!("the page under a capture didn't scroll: {problem}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics(css: f64, zoom: f64, device: f64) -> Value {
        json!({
            "cssVisualViewport": { "clientWidth": css, "zoom": zoom },
            "visualViewport": { "clientWidth": device },
        })
    }

    #[test]
    fn page_zoom_never_counts_as_the_screens_scale() {
        for (scale, zoom) in [(1.0, 1.0), (1.5, 1.0), (1.5, 1.25), (2.0, 0.5)] {
            let points = 900.0;
            let read = screen_scale(&metrics(points / zoom, zoom, points * scale)).unwrap();
            assert!((read - scale).abs() < 1e-9, "{read} for {scale} at {zoom}");
        }
        assert_eq!(screen_scale(&metrics(0.0, 1.0, 900.0)), None);
        assert_eq!(screen_scale(&metrics(900.0, 0.0, 900.0)), None);
        assert_eq!(screen_scale(&json!({})), None);
    }

    #[test]
    fn a_wheel_lands_where_the_pointer_is_on_a_zoomed_page() {
        let wheel = wheel_over_page((500.0, 300.0), (0.0, -100.0), 1.25);
        assert_eq!(
            wheel,
            json!({ "type": "mouseWheel", "x": 400.0, "y": 240.0, "deltaX": 0.0, "deltaY": 80.0 })
        );
    }

    #[test]
    fn a_frame_keeps_its_pixels_and_is_sized_in_points() {
        let mut png = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut png),
            &[10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255],
            3,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        let first = frame_of(&png, 1.5, 7).unwrap();
        assert!(first.is_whole());
        assert_eq!((first.points_width, first.points_height), (2.0, 1.0 / 1.5));
        assert_eq!(first.bgra[..4], [30, 20, 10, 255]);
        assert_eq!(first.frame, 7);
        assert!(frame_of(b"not a png", 1.0, 8).is_none());
    }
}

#[cfg(test)]
mod tests {
    use ardia_state::WindowId;
    use base64::Engine as _;

    use super::{PAGES, PageCapture as _};
    use crate::tab_lifecycle::tests::World;

    fn capturing(world: &World, png: &[u8], wants_bitmap: bool) -> (WindowId, crate::shell::Shell) {
        let app = &world.app;
        let window = app.store().snapshot().window_order[0].clone();
        let source = crate::capture::save::CaptureSource {
            profile: ardia_state::ProfileId::new("default"),
            url: "https://source.example/page".to_owned(),
        };
        let consent = ardia_telemetry::consent_now();
        let (attempt, _) = app
            .bridge
            .lock()
            .capture
            .pages
            .begin(&world.front, &window, consent.clone(), Some(source))
            .unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(png);
        let turn = wants_bitmap.then(crate::capture::full_page::BitmapTurn::wait);
        let picture = crate::capture::full_page::decoded(data, turn);
        app.full_page_decoded(&world.front, attempt, consent, picture, (4.0, 3.0));
        let shell = crate::shell::Shell::new(app.clone(), crate::shell::ShellMode::Standalone);
        (window, shell)
    }

    fn told(world: &World, window: &WindowId) -> Vec<(String, Option<String>, bool)> {
        world.app.store().snapshot().windows[window]
            .chrome
            .toasts
            .iter()
            .map(|toast| {
                (
                    toast.message.clone(),
                    toast.icon.clone(),
                    toast.action.is_some(),
                )
            })
            .collect()
    }

    #[gpui::test]
    fn a_capture_says_copied_only_once_the_clipboard_took_it(cx: &mut gpui::TestAppContext) {
        let _alone = crate::capture::tests::ONE_BITMAP.lock();
        let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
        let png = crate::capture::tests::png_of(4, 3);
        for refuses in [false, true] {
            let _started = crate::telemetry::test_client::start_isolated(true);
            let _ = ardia_telemetry::counts::take(ardia_telemetry::consent_now().as_ref());
            let world = World::new(1);
            let others = world.app.poll_parked();
            let (window, mut shell) = capturing(&world, &png, PAGES.wants_bitmap(&world.app));
            assert_eq!(world.app.poll_parked(), others + 1);
            assert!(told(&world, &window).is_empty(), "it waits for the write");
            cx.simulate_clipboard_refusing_writes(refuses);
            for effect in world.app.take_effects() {
                if matches!(effect, crate::ShellEffect::CopyImage(_)) {
                    cx.update(|cx| shell.apply(effect, cx));
                }
            }
            assert_eq!(world.app.poll_parked(), others);
            let (message, symbol, expected) = if refuses {
                (
                    "Couldn't copy the capture",
                    crate::capture::FAILED_SYMBOL,
                    [None, Some(1)],
                )
            } else {
                (
                    "Capture copied\n4 × 3",
                    crate::capture::COPIED_SYMBOL,
                    [Some(1), None],
                )
            };
            assert_eq!(
                told(&world, &window),
                [(message.to_owned(), Some(symbol.to_owned()), true)],
                "it can be saved either way"
            );
            let counts = ardia_telemetry::counts::take(ardia_telemetry::consent_now().as_ref());
            let counted = ["captures_of_pages", "captures_failed"]
                .map(|field| counts.get(field).and_then(serde_json::Value::as_u64));
            assert_eq!(counted, expected);
            if !refuses {
                let copied = cx.read_from_clipboard().expect("the capture");
                let formats: Vec<_> = copied
                    .entries()
                    .iter()
                    .map(|entry| match entry {
                        gpui::ClipboardEntry::Image(image) => image.format,
                        other => panic!("only pictures are copied, not {other:?}"),
                    })
                    .collect();
                let bitmap = cfg!(windows).then_some(gpui::ImageFormat::Bmp);
                let expected: Vec<_> = std::iter::once(gpui::ImageFormat::Png)
                    .chain(bitmap)
                    .collect();
                assert_eq!(formats, expected);
                let first = gpui::Image::from_bytes(gpui::ImageFormat::Png, png.clone());
                assert_eq!(copied.entries()[0], gpui::ClipboardEntry::Image(first));
            }
        }
    }

    #[gpui::test]
    fn a_capture_given_up_while_its_copy_waits_leaves_the_clipboard_alone(
        cx: &mut gpui::TestAppContext,
    ) {
        let _alone = crate::capture::tests::ONE_BITMAP.lock();
        let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
        let world = World::new(1);
        let others = world.app.poll_parked();
        let (window, mut shell) = capturing(&world, &crate::capture::tests::png_of(4, 3), true);
        let copied_since = gpui::ClipboardItem::new_string("copied since".to_owned());
        cx.write_to_clipboard(copied_since.clone());
        world.app.capture_document_committed(&world.front);
        let copies: Vec<_> = world
            .app
            .take_effects()
            .into_iter()
            .filter(|effect| matches!(effect, crate::ShellEffect::CopyImage(_)))
            .collect();
        assert_eq!(copies.len(), 1, "the copy was already on its way");
        for effect in copies {
            cx.update(|cx| shell.apply(effect, cx));
        }
        assert_eq!(cx.read_from_clipboard(), Some(copied_since));
        assert_eq!(world.app.poll_parked(), others);
        assert!(told(&world, &window).is_empty());
        assert!(!*crate::capture::full_page::TURN_TAKEN.lock());
    }

    #[gpui::test]
    fn a_capture_whose_copy_is_lost_ends(cx: &mut gpui::TestAppContext) {
        let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
        let world = World::new(1);
        let others = world.app.poll_parked();
        let (window, _shell) = capturing(&world, &crate::capture::tests::png_of(4, 3), false);
        drop(world.app.take_effects());
        assert_eq!(world.app.poll_parked(), others, "nothing waits forever");
        let pages = &world.app.bridge.lock().capture.pages;
        assert!(!pages.is_running(&world.front));
        assert_eq!(
            told(&world, &window),
            [(
                crate::capture::NOT_CAPTURED.to_owned(),
                Some(crate::capture::FAILED_SYMBOL.to_owned()),
                false
            )]
        );
    }

    #[gpui::test]
    fn a_capture_too_large_for_a_bitmap_is_still_copied_and_can_be_saved(
        cx: &mut gpui::TestAppContext,
    ) {
        let _alone = crate::capture::tests::ONE_BITMAP.lock();
        let _threads = crate::test_fixtures::AppThreads::may_wake_windows(cx);
        let mut png = crate::capture::tests::png_of(4, 3);
        crate::capture::tests::change_header(&mut png, 16, &[0, 0, 255, 255, 0, 0, 255, 255]);
        png.truncate(33);
        let world = World::new(1);
        let (window, mut shell) = capturing(&world, &png, true);
        for effect in world.app.take_effects() {
            if matches!(effect, crate::ShellEffect::CopyImage(_)) {
                cx.update(|cx| shell.apply(effect, cx));
            }
        }
        world.app.poll_parked();
        let message = "Capture copied\n65535 × 65535".to_owned();
        let symbol = Some(crate::capture::COPIED_SYMBOL.to_owned());
        assert_eq!(told(&world, &window), [(message, symbol, true)]);
        let image = gpui::Image::from_bytes(gpui::ImageFormat::Png, png);
        assert_eq!(
            cx.read_from_clipboard(),
            Some(gpui::ClipboardItem::new_image(&image))
        );
    }
}
