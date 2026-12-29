use futures::channel::oneshot;
use gpui::{Bounds, Pixels};

use crate::host::NativeMenuItem;

pub(in crate::mock) const SHOWS_POPUPS: bool = false;

pub(in crate::mock) fn show_popup(
    _items: Vec<NativeMenuItem>,
    _bounds: Bounds<Pixels>,
) -> Option<oneshot::Receiver<Option<String>>> {
    None
}
