//! Tests of resolving a font when neither it nor any fallback loads. See
//! [`crate::fast::text`].

use std::{
    borrow::Cow,
    cell::Cell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use anyhow::anyhow;
use futures::{FutureExt as _, channel::oneshot, future::LocalBoxFuture};

use crate::{
    Bounds, Context, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, IntoElement,
    LineLayout, NoopTextSystem, Pixels, PlatformTextSystem, Render, RenderGlyphParams, Result,
    Size, TestAppContext, TextRenderingMode, TextSystem, Window, div, font,
};

/// The UI font, the only one the system loads.
const UI: FontId = FontId(0);

/// A system whose fonts all fail to load but the UI font's, as on a Mac whose
/// fonts on disk all have traits CoreText can't read.
#[derive(Default)]
struct OnlyUiFont {
    asked: AtomicUsize,
    late: Mutex<Option<oneshot::Receiver<bool>>>,
}

impl PlatformTextSystem for OnlyUiFont {
    fn add_fonts(&self, _: Vec<Cow<'static, [u8]>>) -> Result<()> {
        Ok(())
    }

    fn install_late_fonts(self: Arc<Self>) -> Option<LocalBoxFuture<'static, bool>> {
        let late = self.late.lock().unwrap().take()?;
        Some(
            late.map(|installed| installed.unwrap_or(false))
                .boxed_local(),
        )
    }

    fn all_font_names(&self) -> Vec<String> {
        Vec::new()
    }

    fn font_id(&self, font: &Font) -> Result<FontId> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        if font.family.as_ref() == "UI" {
            Ok(UI)
        } else {
            Err(anyhow!("no font found"))
        }
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        NoopTextSystem.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        NoopTextSystem.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        NoopTextSystem.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        NoopTextSystem.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        NoopTextSystem.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, _: FontId, _: Pixels) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}

#[test]
fn a_font_with_no_fallback_that_loads_takes_a_font_that_resolved() {
    let text_system = TextSystem::new(Arc::new(OnlyUiFont::default()));
    assert_eq!(text_system.resolve_font(&font("UI")), UI);

    let mut menlo = font("Menlo");
    menlo.features = crate::FontFeatures::disable_ligatures();
    assert_eq!(text_system.resolve_font(&menlo), UI);
    assert_eq!(text_system.resolve_font(&menlo), UI, "and keeps it");
}

#[test]
#[should_panic(expected = "failed to resolve font 'Menlo'")]
fn a_font_with_nothing_resolved_before_it_still_panics() {
    let text_system = TextSystem::new(Arc::new(OnlyUiFont::default()));
    text_system.resolve_font(&font("Menlo"));
}

struct CountsRenders(Rc<Cell<usize>>);

impl Render for CountsRenders {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        div()
    }
}

#[test]
fn late_fonts_resolve_fonts_again_and_redraw_open_windows() {
    let (installed, late) = oneshot::channel();
    let fonts = Arc::new(OnlyUiFont {
        late: Mutex::new(Some(late)),
        ..Default::default()
    });
    let mut cx = TestAppContext::with_text_system(fonts.clone());
    let renders = Rc::new(Cell::new(0));
    cx.add_window(|_, _| CountsRenders(renders.clone()));
    cx.run_until_parked();
    let times_asked = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.text_system().resolve_font(&font("UI")));
        fonts.asked.load(Ordering::Relaxed)
    };
    let (asked, rendered) = (times_asked(&mut cx), renders.get());
    assert_eq!(times_asked(&mut cx), asked);
    cx.run_until_parked();
    assert_eq!(renders.get(), rendered);
    installed.send(true).unwrap();
    cx.run_until_parked();
    assert!(renders.get() > rendered);
    assert_eq!(times_asked(&mut cx), asked + 1);
}
