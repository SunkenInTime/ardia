use std::{cell::Cell, rc::Rc};

pub(crate) type Picker = (
    futures::future::BoxFuture<'static, Option<ashpd::WindowIdentifier>>,
    Option<OpenPicker>,
);

#[derive(Clone, Default)]
pub(crate) struct OpenPickers(Rc<Cell<bool>>);

impl OpenPickers {
    pub(crate) fn any(&self) -> bool {
        self.0.get()
    }

    pub(crate) fn open(&self) -> Result<OpenPicker, PickerIsOpen> {
        if self.any() {
            return Err(PickerIsOpen);
        }
        self.0.set(true);
        Ok(OpenPicker(self.0.clone()))
    }
}

#[derive(Debug)]
pub(crate) struct OpenPicker(Rc<Cell<bool>>);

#[derive(Debug)]
pub(crate) struct PickerIsOpen;

impl Drop for OpenPicker {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_has_one_picker_at_a_time() {
        let window = OpenPickers::default();
        assert!(!window.any());
        let first = window.open().expect("nothing is open yet");
        assert!(window.clone().open().is_err(), "one is still open");
        assert!(window.any(), "the refused one changes nothing");
        assert!(OpenPickers::default().open().is_ok(), "another window's");
        drop(first);
        assert!(!window.any());
        assert!(window.open().is_ok());
    }
}
