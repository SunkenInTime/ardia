use std::sync::Weak;

use ardia_engine::{BrowserEngine, CapturedImage, EngineTabId, Reply};
use ardia_state::TabId;

use crate::capture::{PageCapture, PagePicture, copy_png_here, desktop_copy_reaches_clipboard};
use crate::coordinator::AppCoordinator;

pub(crate) static PAGES: AppCopies = AppCopies;

pub(crate) struct AppCopies;

impl PageCapture for AppCopies {
    fn takes_frames(&self) -> bool {
        false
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

    fn forward_current_scroll(&self, _: &AppCoordinator, _: &TabId) {}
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
