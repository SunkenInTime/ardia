use std::cell::{Cell, RefCell};
use std::prelude::v1::test;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::fast::font_faces::{FontFaceIds, MAX_FALLBACK_FACES};

#[repr(C)]
struct FakeFace {
    vtable: *const IDWriteFontFace3_Vtbl,
    references: AtomicU32,
    real: RefCell<IDWriteFontFace3>,
}

thread_local! {
    static WATCHED: RefCell<Option<Arc<DirectWriteTextSystem>>> = const { RefCell::new(None) };
    static CALLS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

fn fake(this: *mut c_void) -> &'static FakeFace {
    unsafe { &*this.cast::<FakeFace>() }
}

fn real(this: *mut c_void) -> IDWriteFontFace3 {
    WATCHED.with_borrow(|watched| {
        if let Some(system) = watched {
            let (calls, locked) = CALLS.get();
            let held = system.state.try_write().is_none();
            CALLS.set((calls + 1, locked + usize::from(held)));
        }
    });
    fake(this).real.borrow().clone()
}

unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const GUID,
    interface: *mut *mut c_void,
) -> HRESULT {
    let known = [
        IUnknown::IID,
        IDWriteFontFace::IID,
        IDWriteFontFace1::IID,
        IDWriteFontFace2::IID,
        IDWriteFontFace3::IID,
    ];
    unsafe {
        if !known.contains(&*iid) {
            *interface = std::ptr::null_mut();
            return E_NOINTERFACE;
        }
        add_ref(this);
        *interface = this;
    }
    S_OK
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    fake(this).references.fetch_add(1, Ordering::SeqCst) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    fake(this).references.fetch_sub(1, Ordering::SeqCst) - 1
}

unsafe extern "system" fn weight(this: *mut c_void) -> DWRITE_FONT_WEIGHT {
    unsafe { real(this).GetWeight() }
}

unsafe extern "system" fn style(this: *mut c_void) -> DWRITE_FONT_STYLE {
    unsafe { real(this).GetStyle() }
}

unsafe extern "system" fn simulations(this: *mut c_void) -> DWRITE_FONT_SIMULATIONS {
    unsafe { real(this).GetSimulations() }
}

unsafe extern "system" fn is_color_font(this: *mut c_void) -> BOOL {
    unsafe { real(this).IsColorFont() }
}

unsafe extern "system" fn metrics(this: *mut c_void, metrics: *mut DWRITE_FONT_METRICS1) {
    unsafe { real(this).GetMetrics(metrics) }
}

unsafe extern "system" fn family_names(this: *mut c_void, names: *mut *mut c_void) -> HRESULT {
    let real = real(this);
    unsafe { (Interface::vtable(&real).GetFamilyNames)(real.as_raw(), names) }
}

unsafe extern "system" fn design_glyph_metrics(
    this: *mut c_void,
    glyphs: *const u16,
    count: u32,
    metrics: *mut DWRITE_GLYPH_METRICS,
    sideways: BOOL,
) -> HRESULT {
    unsafe { real(this).GetDesignGlyphMetrics(glyphs, count, metrics, sideways.as_bool()) }.into()
}

unsafe extern "system" fn glyph_indices(
    this: *mut c_void,
    codepoints: *const u32,
    count: u32,
    indices: *mut u16,
) -> HRESULT {
    unsafe { real(this).GetGlyphIndices(codepoints, count, indices) }.into()
}

#[derive(Default)]
struct FaceMemory(Vec<&'static FakeFace>);

impl FaceMemory {
    fn create(&mut self, face: &IDWriteFontFace3) -> IDWriteFontFace3 {
        let freed = self
            .0
            .iter()
            .find(|place| place.references.load(Ordering::SeqCst) == 0);
        let place = match freed {
            Some(place) => *place,
            None => {
                let mut vtable = unsafe { std::ptr::read(Interface::vtable(face)) };
                vtable.GetWeight = weight;
                vtable.GetStyle = style;
                vtable.GetFamilyNames = family_names;
                vtable.base__.IsColorFont = is_color_font;
                vtable.base__.base__.GetMetrics = metrics;
                let base = &mut vtable.base__.base__.base__;
                base.GetSimulations = simulations;
                base.GetDesignGlyphMetrics = design_glyph_metrics;
                base.GetGlyphIndices = glyph_indices;
                base.base__ = IUnknown_Vtbl {
                    QueryInterface: query_interface,
                    AddRef: add_ref,
                    Release: release,
                };
                let place: &'static FakeFace = Box::leak(Box::new(FakeFace {
                    vtable: Box::leak(Box::new(vtable)),
                    references: AtomicU32::new(0),
                    real: RefCell::new(face.clone()),
                }));
                self.0.push(place);
                place
            }
        };
        place.real.replace(face.clone());
        place.references.store(1, Ordering::SeqCst);
        unsafe { IDWriteFontFace3::from_raw(std::ptr::from_ref(place).cast_mut().cast()) }
    }
}

fn draw(system: &DirectWriteTextSystem, face: &IDWriteFontFace3) -> Result<FontId> {
    let text = [u16::from(b'a')];
    let layout = unsafe {
        let format = system.components.factory.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            16.0,
            &system.components.locale,
        )?;
        system
            .components
            .factory
            .CreateTextLayout(&text, &format, 100.0, 100.0)?
    };
    let (glyph, advance, offset, cluster) = (1, 8.0, DWRITE_GLYPH_OFFSET::default(), 0);
    let run = DWRITE_GLYPH_RUN {
        fontFace: ManuallyDrop::new(Some(unsafe { std::ptr::read(&****face) })),
        fontEmSize: 16.0,
        glyphCount: 1,
        glyphIndices: &glyph,
        glyphAdvances: &advance,
        glyphOffsets: &offset,
        isSideways: BOOL(0),
        bidiLevel: 0,
    };
    let description = DWRITE_GLYPH_RUN_DESCRIPTION {
        localeName: PCWSTR::null(),
        string: PCWSTR(text.as_ptr()),
        stringLength: 1,
        clusterMap: &cluster,
        textPosition: 0,
    };
    let mut runs = Vec::new();
    let mut context = RendererContext {
        text_system: system,
        used_write: &mut false,
        index_converter: StringIndexConverter::new("a"),
        runs: &mut runs,
        layout: &layout,
        width: 0.0,
    };
    unsafe {
        system.components.text_renderer.0.DrawGlyphRun(
            Some((&raw mut context).cast::<c_void>().cast_const()),
            0.0,
            0.0,
            DWRITE_MEASURING_MODE_NATURAL,
            &run,
            &description,
            None,
        )?;
    }
    Ok(runs[0].font_id)
}

fn loaded_face(system: &DirectWriteTextSystem, family: &'static str) -> Result<IDWriteFontFace3> {
    let font_id = system.font_id(&gpui::font(family))?;
    Ok(system.font(font_id).font_face.clone())
}

fn family_of(system: &DirectWriteTextSystem, font_id: FontId) -> String {
    system.font(font_id).font_family_h.to_string()
}

const FAMILIES: [&str; 2] = ["Segoe UI", "Consolas"];

#[test]
fn a_face_at_a_freed_address_draws_with_its_own_font_in_every_order() -> Result<()> {
    const STEPS: u32 = 4;
    let loader = DirectWriteTextSystem::new()?;
    let faces = [
        loaded_face(&loader, FAMILIES[0])?,
        loaded_face(&loader, FAMILIES[1])?,
    ];
    let mut memory = FaceMemory::default();
    let freed = memory.create(&faces[0]).as_raw();
    assert_eq!(memory.create(&faces[1]).as_raw(), freed);

    for order in 0..4usize.pow(STEPS) {
        let system = DirectWriteTextSystem::new()?;
        let mut memory = FaceMemory::default();
        let mut held = Vec::new();
        for step in 0..STEPS {
            let choice = order / 4usize.pow(step) % 4;
            let (family, hold) = (choice % 2, choice / 2 == 1);
            let face = memory.create(&faces[family]);
            for _ in 0..2 {
                let font_id = draw(&system, &face)?;
                assert_eq!(
                    family_of(&system, font_id),
                    FAMILIES[family],
                    "order {order}, step {step}"
                );
            }
            if hold {
                held.push(face);
            }
        }
    }
    Ok(())
}

#[test]
fn kept_fallback_faces_stay_bounded_and_loaded_fonts_keep_their_ids() -> Result<()> {
    let system = DirectWriteTextSystem::new()?;
    let faces = [
        loaded_face(&system, FAMILIES[0])?,
        loaded_face(&system, FAMILIES[1])?,
    ];
    let mut memory = FaceMemory::default();
    let loaded = memory.create(&faces[0]);
    let mut loaded_ids = Vec::new();
    for feature in ["ss01", "ss02"] {
        loaded_ids.push(system.font_id(&Font {
            features: FontFeatures(Arc::new(vec![(feature.into(), 1)])),
            ..gpui::font("Segoe UI")
        })?);
    }
    {
        let state = &mut *system.state.write();
        state.font_face_ids = FontFaceIds::default();
        for font_id in &loaded_ids {
            let info = &state.fonts[font_id.0];
            state.fonts[font_id.0] = Arc::new(FontInfo {
                font_family_h: info.font_family_h.clone(),
                font_face: loaded.clone(),
                features: info.features.clone(),
                fallbacks: None,
                font_collection: info.font_collection.clone(),
            });
            state.font_face_ids.insert(&loaded, *font_id, &state.fonts);
        }
    }
    for step in 0..3 * MAX_FALLBACK_FACES {
        let family = step % 2;
        let face = memory.create(&faces[family]);
        let font_id = draw(&system, &face)?;
        assert_eq!(family_of(&system, font_id), FAMILIES[family], "face {step}");
        assert_eq!(draw(&system, &loaded)?, loaded_ids[1], "face {step}");
    }
    let (loaded_faces, face_being_drawn) = (1, 1);
    assert_eq!(
        memory.0.len(),
        MAX_FALLBACK_FACES + loaded_faces + face_being_drawn
    );
    Ok(())
}

#[test]
fn font_metrics_are_read_without_the_text_system_lock() -> Result<()> {
    let system = Arc::new(DirectWriteTextSystem::new()?);
    let font_id = system.font_id(&gpui::font("Segoe UI"))?;
    let glyph = system.glyph_for_char(font_id, 'a').unwrap();
    let expected = (
        system.font_metrics(font_id),
        system.typographic_bounds(font_id, glyph)?,
        system.advance(font_id, glyph)?,
    );
    let info = system.font(font_id);
    system.state.write().fonts[font_id.0] = Arc::new(FontInfo {
        font_family_h: info.font_family_h.clone(),
        font_face: FaceMemory::default().create(&info.font_face),
        features: info.features.clone(),
        fallbacks: None,
        font_collection: info.font_collection.clone(),
    });
    WATCHED.set(Some(system.clone()));
    let actual = (
        system.font_metrics(font_id),
        system.typographic_bounds(font_id, glyph)?,
        system.advance(font_id, glyph)?,
    );
    assert_eq!(system.glyph_for_char(font_id, 'a'), Some(glyph));
    WATCHED.set(None);
    assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
    assert_eq!(CALLS.get(), (4, 0), "calls, and calls made under the lock");
    Ok(())
}
