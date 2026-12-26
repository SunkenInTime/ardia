use std::cell::RefCell;

use crate::ClipboardItem;

#[derive(Default)]
pub(super) struct Selection(RefCell<Option<ClipboardItem>>);

impl Selection {
    pub(super) fn read(&self) -> Option<ClipboardItem> {
        self.0.borrow().clone()
    }

    pub(super) fn write(&self, item: ClipboardItem) {
        self.0.replace(Some(item));
    }
}

pub(super) struct PrivateClipboard {
    pub(super) clipboard: Selection,
    copied: Box<dyn Fn(&ClipboardItem)>,
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    pub(super) primary: Selection,
}

impl PrivateClipboard {
    pub(super) fn new(copied: impl Fn(&ClipboardItem) + 'static) -> Self {
        Self {
            clipboard: Selection::default(),
            copied: Box::new(copied),
            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
            primary: Selection::default(),
        }
    }

    pub(super) fn copy(&self, item: ClipboardItem) {
        (self.copied)(&item);
        self.clipboard.write(item);
    }
}
