use futures::channel::oneshot;
use gpui::{Bounds, Pixels};

use crate::host::NativeMenuItem;

pub(in crate::mock) const SHOWS_POPUPS: bool = true;

pub(in crate::mock) fn show_popup(
    items: Vec<NativeMenuItem>,
    bounds: Bounds<Pixels>,
) -> Option<oneshot::Receiver<Option<String>>> {
    let (answer, reply) = oneshot::channel();
    let (ids, options): (Vec<_>, Vec<_>) = items
        .into_iter()
        .map(|item| {
            (
                item.id,
                gpui_macos::PopupOption {
                    title: item.title,
                    symbol: item.symbol,
                    checked: item.checked,
                    enabled: item.enabled,
                    separator: item.separator,
                },
            )
        })
        .unzip();
    gpui_macos::show_popup(options, bounds, move |index| {
        let _ = answer.send(index.and_then(|i| ids.get(i).cloned()));
    });
    Some(reply)
}
