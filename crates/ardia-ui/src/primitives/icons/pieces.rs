use std::rc::Rc;
use std::sync::Arc;

use gpui::{Bounds, Pixels};

use crate::primitives::symbol_glyphs::{InkGained, SymbolMask};

pub struct PlacedGlyph {
    pub bounds: Bounds<Pixels>,
    pub scale_factor: f32,
    pub point: f32,
    pub mask: Option<Arc<SymbolMask>>,
    pub gained: Option<Arc<InkGained>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphPiece {
    pub clip: Bounds<Pixels>,
    pub opacity: f32,
    pub scale: f32,
    pub glyph: Option<&'static str>,
    pub over: Option<f32>,
}

impl GlyphPiece {
    pub fn of_own(clip: Bounds<Pixels>, opacity: f32, scale: f32) -> Self {
        GlyphPiece {
            clip,
            opacity,
            scale,
            glyph: None,
            over: None,
        }
    }
}

pub type GlyphPieces = Rc<dyn Fn(&PlacedGlyph) -> Vec<GlyphPiece>>;
