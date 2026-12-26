use std::{cell::Cell, rc::Rc};

#[derive(Clone, Default)]
pub(crate) struct OpenPickers(Rc<Cell<usize>>);

impl OpenPickers {
    pub(crate) fn any(&self) -> bool {
        self.0.get() > 0
    }

    pub(crate) fn opened(&self) -> OpenPicker {
        self.0.update(|open| open + 1);
        OpenPicker(self.0.clone())
    }
}

pub(crate) struct OpenPicker(Rc<Cell<usize>>);

impl Drop for OpenPicker {
    fn drop(&mut self) {
        self.0.update(|open| open - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_has_a_picker_until_the_last_one_ends() {
        let window = OpenPickers::default();
        assert!(!window.any());
        let first = window.opened();
        let second = window.clone().opened();
        drop(first);
        assert!(window.any());
        drop(second);
        assert!(!window.any());
    }
}
