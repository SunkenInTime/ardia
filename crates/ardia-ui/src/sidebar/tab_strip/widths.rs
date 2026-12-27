use std::collections::{HashMap, HashSet};

use ardia_state::WindowId;
use gpui::FontId;

pub(crate) const STALE_STRIP_WIDTHS_KEPT: usize = 512;

pub(super) type WidthKey = (String, u32);

#[derive(Default)]
pub(super) struct StripWidths {
    widths: HashMap<u32, HashMap<String, (f32, u64)>>,
    shown: HashMap<WindowId, Vec<WidthKey>>,
    pub(super) count: usize,
    clock: u64,
    font: Option<FontId>,
}

impl StripWidths {
    pub(super) fn measure_in(&mut self, font: FontId) {
        if self.font != Some(font) {
            self.font = Some(font);
            self.widths.clear();
            self.count = 0;
        }
    }

    pub(super) fn missing_in(
        &mut self,
        font: FontId,
        mut texts: Vec<(String, f32)>,
    ) -> Vec<(String, f32)> {
        self.measure_in(font);
        texts.retain(|(text, size)| self.width(text, size.to_bits()).is_none());
        texts
    }

    pub(super) fn width(&self, text: &str, size_bits: u32) -> Option<f32> {
        self.widths
            .get(&size_bits)
            .and_then(|by_text| by_text.get(text))
            .map(|(width, _)| *width)
    }

    pub(super) fn note(&mut self, key: WidthKey, width: f32) {
        self.clock += 1;
        let (text, size_bits) = key;
        let existed = self
            .widths
            .entry(size_bits)
            .or_default()
            .insert(text, (width, self.clock))
            .is_some();
        if !existed {
            self.count += 1;
        }
        let shown: usize = self.shown.values().map(Vec::len).sum();
        if self.count > shown + STALE_STRIP_WIDTHS_KEPT {
            self.forget_stale();
        }
    }

    pub(super) fn show(&mut self, window: &WindowId, keys: Vec<WidthKey>) {
        if self.shown.get(window) == Some(&keys) {
            return;
        }
        self.clock += 1;
        for (text, size_bits) in &keys {
            if let Some((_, used)) = self
                .widths
                .get_mut(size_bits)
                .and_then(|by_text| by_text.get_mut(text.as_str()))
            {
                *used = self.clock;
            }
        }
        self.shown.insert(window.clone(), keys);
        self.forget_stale();
    }

    pub(super) fn forget_window(&mut self, window: &WindowId) {
        if self.shown.remove(window).is_some() {
            self.forget_stale();
        }
    }

    fn forget_stale(&mut self) {
        let shown: HashSet<(&str, u32)> = self
            .shown
            .values()
            .flatten()
            .map(|(text, size_bits)| (text.as_str(), *size_bits))
            .collect();
        let mut stale: Vec<(u64, u32, String)> = Vec::new();
        for (&size_bits, by_text) in &self.widths {
            for (text, &(_, used)) in by_text {
                if !shown.contains(&(text.as_str(), size_bits)) {
                    stale.push((used, size_bits, text.clone()));
                }
            }
        }
        if stale.len() <= STALE_STRIP_WIDTHS_KEPT {
            return;
        }
        let excess = stale.len() - STALE_STRIP_WIDTHS_KEPT * 3 / 4;
        stale.sort_unstable_by_key(|(used, _, _)| *used);
        for (_, size_bits, text) in stale.into_iter().take(excess) {
            if let Some(by_text) = self.widths.get_mut(&size_bits)
                && by_text.remove(&text).is_some()
            {
                self.count = self.count.saturating_sub(1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_labels_keep_their_storage_and_are_measured_again_in_a_new_font() {
        let mut widths = StripWidths::default();
        widths.measure_in(FontId(1));
        widths.note(("First".into(), 12f32.to_bits()), 30.);
        let labels = vec![("First".to_owned(), 12.), ("Second".to_owned(), 12.)];
        let buffer = labels.as_ptr();
        let second = labels[1].0.as_ptr();
        let missing = widths.missing_in(FontId(1), labels);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing.as_ptr(), buffer);
        assert_eq!(missing[0].0.as_ptr(), second);
        let first = vec![("First".to_owned(), 12.)];
        assert_eq!(widths.missing_in(FontId(2), first).len(), 1);
    }
}
