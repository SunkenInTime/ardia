use std::cell::Cell;
use std::ops::Deref;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use collections::HashMap;
use gpui::{FontId, FontRun, LineLayout, Pixels};
use gpui_util::ResultExt;
use windows::{
    Win32::Graphics::DirectWrite::{DWRITE_FONT_STRETCH_NORMAL, IDWriteTextFormat1},
    core::Interface,
};

use crate::direct_write::{
    DirectWriteComponents, DirectWriteState, DirectWriteTextSystem, glyphless_layout,
};

const MAX_FORMATS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FormatKey {
    font_id: FontId,
    font_size_bits: u32,
}

#[derive(Default)]
pub(crate) struct TextFormatCache {
    formats: HashMap<FormatKey, IDWriteTextFormat1>,
    #[cfg(test)]
    formats_created: usize,
    #[cfg(test)]
    read_path_hits: AtomicUsize,
}

impl TextFormatCache {
    pub(crate) fn clear(&mut self) {
        self.formats.clear();
    }
}

pub(crate) enum Shaper<'a> {
    Read(&'a DirectWriteState),
    Write(&'a mut DirectWriteState),
}

impl Deref for Shaper<'_> {
    type Target = DirectWriteState;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Read(state) => state,
            Self::Write(state) => state,
        }
    }
}

pub(crate) enum ShapeError {
    NeedsWrite,
    Failed(anyhow::Error),
}

impl From<windows::core::Error> for ShapeError {
    fn from(error: windows::core::Error) -> Self {
        Self::Failed(error.into())
    }
}

thread_local! {
    static TEXT_SCRATCH: Cell<Vec<u16>> = const { Cell::new(Vec::new()) };
}

pub(crate) fn format<'a>(
    shaper: &'a mut Shaper<'_>,
    components: &DirectWriteComponents,
    font_id: FontId,
    font_size: Pixels,
) -> Result<&'a IDWriteTextFormat1, ShapeError> {
    let key = FormatKey {
        font_id,
        font_size_bits: font_size.as_f32().to_bits(),
    };
    let state = match shaper {
        Shaper::Read(state) => {
            return state
                .text_formats
                .formats
                .get(&key)
                .ok_or(ShapeError::NeedsWrite);
        }
        Shaper::Write(state) => &mut **state,
    };
    let cache = &mut state.text_formats;
    if !cache.formats.contains_key(&key) {
        let font_info = &state.fonts[font_id.0];
        let format = unsafe {
            let format: IDWriteTextFormat1 = components
                .factory
                .CreateTextFormat(
                    &font_info.font_family_h,
                    &font_info.font_collection,
                    font_info.font_face.GetWeight(),
                    font_info.font_face.GetStyle(),
                    DWRITE_FONT_STRETCH_NORMAL,
                    font_size.as_f32(),
                    &components.locale,
                )?
                .cast()?;
            if let Some(ref fallbacks) = font_info.fallbacks {
                format.SetFontFallback(fallbacks)?;
            }
            format
        };
        #[cfg(test)]
        {
            cache.formats_created += 1;
        }
        if cache.formats.len() >= MAX_FORMATS {
            cache.formats.clear();
        }
        cache.formats.insert(key, format);
    }
    Ok(&cache.formats[&key])
}

pub(crate) fn layout_line(
    system: &DirectWriteTextSystem,
    text: &str,
    font_size: Pixels,
    runs: &[FontRun],
) -> LineLayout {
    let state = system.state.read();
    let shaped = shape_with_scratch(
        &mut Shaper::Read(&state),
        &system.components,
        text,
        font_size,
        runs,
    );
    #[cfg(test)]
    if shaped.is_ok() {
        state
            .text_formats
            .read_path_hits
            .fetch_add(1, Ordering::Relaxed);
    }
    drop(state);
    let layout = match shaped {
        Ok(layout) => Ok(layout),
        Err(ShapeError::Failed(error)) => Err(error),
        Err(ShapeError::NeedsWrite) => {
            system
                .state
                .write()
                .layout_line(&system.components, text, font_size, runs)
        }
    };
    layout
        .log_err()
        .unwrap_or_else(|| glyphless_layout(text, font_size))
}

fn shape_with_scratch(
    shaper: &mut Shaper<'_>,
    components: &DirectWriteComponents,
    text: &str,
    font_size: Pixels,
    runs: &[FontRun],
) -> Result<LineLayout, ShapeError> {
    let mut text_wide = TEXT_SCRATCH.take();
    let shaped =
        DirectWriteState::shape_line(shaper, components, text, font_size, runs, &mut text_wide);
    TEXT_SCRATCH.set(text_wide);
    shaped
}

impl DirectWriteState {
    fn layout_line(
        &mut self,
        components: &DirectWriteComponents,
        text: &str,
        font_size: Pixels,
        runs: &[FontRun],
    ) -> Result<LineLayout> {
        match shape_with_scratch(&mut Shaper::Write(self), components, text, font_size, runs) {
            Ok(layout) => Ok(layout),
            Err(ShapeError::Failed(error)) => Err(error),
            Err(ShapeError::NeedsWrite) => unreachable!("already holding the write lock"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::{Barrier, mpsc};
    use std::time::Duration;

    use anyhow::Result;
    use gpui::{
        Font, FontId, FontRun, FontStyle, FontWeight, GlyphId, LineLayout, PlatformTextSystem,
        RenderGlyphParams, ShapedRun, px,
    };
    use windows::{
        Win32::Graphics::DirectWrite::{
            DWRITE_FONT_SIMULATIONS, DWRITE_FONT_STYLE, DWRITE_FONT_WEIGHT,
        },
        core::HSTRING,
    };

    use super::MAX_FORMATS;
    use crate::direct_write::DirectWriteTextSystem;

    const EMOJI: &str = "Hi \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466} \u{2764}\u{FE0F} \u{1F600}";

    fn font(family: &'static str, weight: FontWeight) -> Font {
        Font {
            family: family.into(),
            weight,
            ..Default::default()
        }
    }

    fn whole_line(text: &str, font_id: FontId) -> [FontRun; 1] {
        [FontRun {
            font_id,
            len: text.len(),
        }]
    }

    fn face_descriptor(
        system: &DirectWriteTextSystem,
        font_id: FontId,
    ) -> (
        HSTRING,
        DWRITE_FONT_WEIGHT,
        DWRITE_FONT_STYLE,
        DWRITE_FONT_SIMULATIONS,
    ) {
        let state = system.state.read();
        let font = &state.fonts[font_id.0];
        unsafe {
            (
                font.font_family_h.clone(),
                font.font_face.GetWeight(),
                font.font_face.GetStyle(),
                font.font_face.GetSimulations(),
            )
        }
    }

    fn assert_same_layout(label: &str, actual: &LineLayout, expected: &LineLayout) {
        assert_eq!(actual.font_size, expected.font_size, "{label}: font size");
        assert_eq!(actual.width, expected.width, "{label}: width");
        assert_eq!(actual.ascent, expected.ascent, "{label}: ascent");
        assert_eq!(actual.descent, expected.descent, "{label}: descent");
        assert_eq!(actual.len, expected.len, "{label}: length");
        assert_eq!(actual.runs.len(), expected.runs.len(), "{label}: runs");
        for (run_ix, (actual, expected)) in actual.runs.iter().zip(&expected.runs).enumerate() {
            let glyphs = |run: &ShapedRun| {
                run.glyphs
                    .iter()
                    .map(|glyph| (glyph.id, glyph.position, glyph.index, glyph.is_emoji))
                    .collect::<Vec<_>>()
            };
            assert_eq!(glyphs(actual), glyphs(expected), "{label}: run {run_ix}");
        }
    }

    fn assert_same_fonts(label: &str, actual: &LineLayout, expected: &LineLayout) {
        let fonts = |layout: &LineLayout| {
            layout
                .runs
                .iter()
                .map(|run| run.font_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(fonts(actual), fonts(expected), "{label}: fonts");
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct CacheStats {
        formats: usize,
        created: usize,
        read_hits: usize,
    }

    fn cache_stats(system: &DirectWriteTextSystem) -> CacheStats {
        let state = system.state.read();
        let cache = &state.text_formats;
        CacheStats {
            formats: cache.formats.len(),
            created: cache.formats_created,
            read_hits: cache.read_path_hits.load(Ordering::Relaxed),
        }
    }

    #[test]
    fn warm_lines_shape_under_the_read_lock_exactly_as_under_the_write_lock() -> Result<()> {
        let warm = DirectWriteTextSystem::new()?;
        let font_size = px(16.0);
        let regular = font("Segoe UI", FontWeight::NORMAL);
        let bold = font("Segoe UI", FontWeight::BOLD);
        let consolas = font("Consolas", FontWeight::NORMAL);
        let cases: Vec<(&str, Vec<(&str, &Font)>)> = vec![
            ("latin", vec![("Hello, DirectWrite!", &regular)]),
            (
                "several fonts",
                vec![
                    ("Regular ", &regular),
                    ("", &bold),
                    ("Bold ", &bold),
                    ("Tail", &regular),
                ],
            ),
            ("cjk fallback", vec![("Hello 你好世界 Rust", &regular)]),
            ("hebrew", vec![("שלום world 123", &regular)]),
            ("arabic", vec![("سمك abc", &regular)]),
            ("line separator", vec![("abc\u{2028}שלום", &regular)]),
            ("emoji", vec![(EMOJI, &regular)]),
            ("tabs", vec![("a\tb\t\tc", &regular)]),
            ("missing glyph", vec![("a\u{10FFFF}\u{0301}b", &regular)]),
            (
                "monospace missing glyph",
                vec![("a\u{10FFFF}\u{0301}b", &consolas)],
            ),
        ];

        for (label, spans) in cases {
            let text: String = spans.iter().map(|(span, _)| *span).collect();
            let runs_in = |system: &DirectWriteTextSystem| {
                spans
                    .iter()
                    .map(|(span, font)| {
                        system.font_id(font).map(|font_id| FontRun {
                            font_id,
                            len: span.len(),
                        })
                    })
                    .collect::<Result<Vec<_>>>()
            };
            let runs = runs_in(&warm)?;
            warm.layout_line(&text, font_size, &runs);

            let before = cache_stats(&warm);
            let shared = warm.layout_line(&text, font_size, &runs);
            assert_eq!(
                cache_stats(&warm),
                CacheStats {
                    read_hits: before.read_hits + 1,
                    ..before
                },
                "{label}: a warm line takes only the read lock"
            );

            let exclusive =
                warm.state
                    .write()
                    .layout_line(&warm.components, &text, font_size, &runs)?;
            assert_same_layout(label, &shared, &exclusive);
            assert_same_fonts(label, &shared, &exclusive);

            let cold = DirectWriteTextSystem::new()?;
            let cold_runs = runs_in(&cold)?;
            let uncached =
                cold.state
                    .write()
                    .layout_line(&cold.components, &text, font_size, &cold_runs)?;
            assert_same_layout(label, &shared, &uncached);
            for (shared_run, uncached_run) in shared.runs.iter().zip(&uncached.runs) {
                assert_eq!(
                    face_descriptor(&warm, shared_run.font_id),
                    face_descriptor(&cold, uncached_run.font_id),
                    "{label}: font face"
                );
            }

            match label {
                "cjk fallback" => assert!(
                    shared.runs.iter().any(|run| run.font_id != runs[0].font_id),
                    "the Chinese text comes from a fallback font"
                ),
                "emoji" => assert!(
                    shared
                        .runs
                        .iter()
                        .flat_map(|run| &run.glyphs)
                        .any(|glyph| glyph.is_emoji),
                    "the emoji keep their color glyphs"
                ),
                _ => {}
            }
        }
        Ok(())
    }

    #[test]
    fn a_synthetic_italic_font_gets_its_own_format() -> Result<()> {
        let system = DirectWriteTextSystem::new()?;
        let upright = font("Segoe UI Symbol", FontWeight::NORMAL);
        let italic = Font {
            style: FontStyle::Italic,
            ..upright.clone()
        };
        let text = "slanted";
        for (formats, font) in [(1, &upright), (2, &italic)] {
            let runs = whole_line(text, system.font_id(font)?);
            let first = system.layout_line(text, px(16.0), &runs);
            let again = system.layout_line(text, px(16.0), &runs);
            assert_same_layout("synthetic italic", &again, &first);
            assert_same_fonts("synthetic italic", &again, &first);
            assert_eq!(cache_stats(&system).formats, formats);
            assert_eq!(cache_stats(&system).created, formats);
        }
        Ok(())
    }

    #[test]
    fn a_font_collection_change_clears_the_formats() -> Result<()> {
        let system = DirectWriteTextSystem::new()?;
        let runs = whole_line(
            "hello",
            system.font_id(&font("Segoe UI", FontWeight::NORMAL))?,
        );
        let shape = |text: &str| {
            system.layout_line(text, px(16.0), &runs);
            cache_stats(&system)
        };
        let stats = |formats, created, read_hits| CacheStats {
            formats,
            created,
            read_hits,
        };

        assert_eq!(shape("hello"), stats(1, 1, 0));
        assert_eq!(shape("world"), stats(1, 1, 1));

        system.add_fonts(Vec::new())?;
        assert_eq!(cache_stats(&system), stats(0, 1, 1));
        assert_eq!(shape("hello"), stats(1, 2, 1));
        assert_eq!(shape("world"), stats(1, 2, 2));

        let missing = system.font_id(&font("ArdiaNoSuchFontFamily", FontWeight::NORMAL));
        assert!(missing.is_err());
        assert_eq!(cache_stats(&system), stats(0, 2, 2));
        Ok(())
    }

    #[test]
    fn the_formats_stay_bounded_across_font_sizes() -> Result<()> {
        let system = DirectWriteTextSystem::new()?;
        let runs = whole_line(
            "hello",
            system.font_id(&font("Segoe UI", FontWeight::NORMAL))?,
        );
        let size = |step: usize| px(8.0 + step as f32 * 0.25);
        for step in 0..MAX_FORMATS {
            system.layout_line("hello", size(step), &runs);
        }
        assert_eq!(cache_stats(&system).formats, MAX_FORMATS);

        system.layout_line("hello", size(MAX_FORMATS), &runs);
        let after_overflow = cache_stats(&system);
        assert_eq!(after_overflow.formats, 1);
        system.layout_line("world", size(MAX_FORMATS), &runs);
        assert_eq!(cache_stats(&system).read_hits, after_overflow.read_hits + 1);
        Ok(())
    }

    #[test]
    fn a_warm_line_shapes_while_another_thread_reads() -> Result<()> {
        let system = DirectWriteTextSystem::new()?;
        let text = "Shared read lock probe";
        let runs = whole_line(text, system.font_id(&font("Segoe UI", FontWeight::NORMAL))?);
        let serial = system.layout_line(text, px(16.0), &runs);
        let (sender, receiver) = mpsc::channel();
        let read_guard = system.state.read();
        std::thread::scope(|scope| {
            scope.spawn(|| sender.send(system.layout_line(text, px(16.0), &runs)));
            let received = receiver.recv_timeout(Duration::from_secs(30));
            drop(read_guard);
            let concurrent = received.expect("a warm line waited for another reader");
            assert_same_layout("read lock probe", &concurrent, &serial);
            assert_same_fonts("read lock probe", &concurrent, &serial);
        });
        Ok(())
    }

    #[test]
    fn concurrent_shaping_and_rasterizing_match_serial_results() -> Result<()> {
        const ROUNDS: usize = 50;
        let system = DirectWriteTextSystem::new()?;
        let segoe = system.font_id(&font("Segoe UI", FontWeight::NORMAL))?;
        let font_size = px(16.0);
        let corpus = [
            "Plain Latin text line",
            "Hello 你好世界 Rust",
            "שלום world 123",
            EMOJI,
            "a\tb\t\tc",
        ];
        let shape = |text: &str| system.layout_line(text, font_size, &whole_line(text, segoe));
        let rasterize = |params: &RenderGlyphParams| {
            let bounds = system
                .glyph_raster_bounds(params)
                .expect("glyph raster bounds");
            let bitmap = (bounds.size.width.0 > 0 && bounds.size.height.0 > 0).then(|| {
                system
                    .rasterize_glyph(params, bounds)
                    .expect("glyph bitmap")
            });
            (bounds, bitmap)
        };

        let layouts = corpus.map(|text| {
            shape(text);
            shape(text)
        });
        let glyphs: Vec<RenderGlyphParams> = layouts
            .iter()
            .flat_map(|layout| &layout.runs)
            .flat_map(|run| {
                run.glyphs
                    .iter()
                    .take(2)
                    .map(move |glyph| (run.font_id, glyph))
            })
            .filter(|(_, glyph)| glyph.id != GlyphId(0))
            .map(|(font_id, glyph)| RenderGlyphParams {
                font_id,
                glyph_id: glyph.id,
                font_size,
                subpixel_variant: Default::default(),
                scale_factor: 1.0,
                is_emoji: glyph.is_emoji,
                subpixel_rendering: !glyph.is_emoji,
                dilation: 0,
            })
            .collect();
        assert!(!glyphs.is_empty());
        let rasters: Vec<_> = glyphs.iter().map(rasterize).collect();

        let before = cache_stats(&system);
        let barrier = Barrier::new(3);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    barrier.wait();
                    for _ in 0..ROUNDS {
                        for (text, expected) in corpus.iter().zip(&layouts) {
                            let layout = shape(text);
                            assert_same_layout(text, &layout, expected);
                            assert_same_fonts(text, &layout, expected);
                        }
                    }
                });
            }
            scope.spawn(|| {
                barrier.wait();
                for _ in 0..ROUNDS {
                    for (params, expected) in glyphs.iter().zip(&rasters) {
                        assert!(rasterize(params) == *expected, "raster of {params:?}");
                    }
                }
            });
        });
        assert_eq!(
            cache_stats(&system),
            CacheStats {
                read_hits: before.read_hits + 2 * ROUNDS * corpus.len(),
                ..before
            },
            "every concurrent line takes only the read lock"
        );
        Ok(())
    }
}
