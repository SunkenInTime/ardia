use std::cell::Cell;

use cosmic_text::{Attrs, AttrsList, FontSystem};
use skrifa::{FontRef, MetadataProvider, Tag};

const WEIGHT: [u8; 4] = *b"wght";

thread_local! {
    static COMPARING: Cell<bool> = const { Cell::new(false) };
}

struct Comparing {
    before: bool,
}

impl Drop for Comparing {
    fn drop(&mut self) {
        COMPARING.set(self.before);
    }
}

pub fn only_weights_are_compared() -> bool {
    COMPARING.get()
}

pub fn match_faces(font_system: &mut FontSystem, attrs: &Attrs<'_>) {
    let _comparing = Comparing {
        before: COMPARING.replace(true),
    };
    font_system.get_font_matches(attrs);
}

pub(crate) fn match_faces_of_line(font_system: &mut FontSystem, line: &AttrsList) {
    match_faces(font_system, &line.defaults());
    for (_, attrs) in line.spans_iter() {
        match_faces(font_system, &attrs.as_attrs());
    }
}

pub fn weight_range(font: &[u8], face: u32) -> Option<(f32, f32)> {
    let font = FontRef::from_index(font, face).ok()?;
    let axis = font.axes().get_by_tag(Tag::new(&WEIGHT))?;
    Some((axis.min_value(), axis.max_value()))
}

pub fn font_with_only_a_weight_axis(face: u32, (lightest, heaviest): (f32, f32)) -> Vec<u8> {
    let mut font = Vec::new();
    if face > 0 {
        let fonts = face + 1;
        let first_font = 12 + 4 * fonts;
        font.extend(b"ttcf");
        font.extend(0x0001_0000_u32.to_be_bytes());
        font.extend(fonts.to_be_bytes());
        for _ in 0..fonts {
            font.extend(first_font.to_be_bytes());
        }
    }
    let axes_at = font.len() as u32 + 28;
    font.extend(0x0001_0000_u32.to_be_bytes());
    for value in [1_u16, 16, 0, 0] {
        font.extend(value.to_be_bytes());
    }
    font.extend(b"fvar");
    for value in [0, axes_at, 36] {
        font.extend(value.to_be_bytes());
    }
    for value in [1_u16, 0, 16, 2, 1, 20, 0, 8] {
        font.extend(value.to_be_bytes());
    }
    font.extend(WEIGHT);
    for weight in [lightest, lightest, heaviest] {
        font.extend(((weight * 65_536.0).round() as i32).to_be_bytes());
    }
    for value in [0_u16, 256] {
        font.extend(value.to_be_bytes());
    }
    font
}
