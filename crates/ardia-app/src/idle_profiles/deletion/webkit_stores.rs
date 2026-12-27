use std::time::Duration;

use futures::channel::oneshot::Receiver;

pub(super) use crate::webkit::page::{HAS_STORES as EXIST, remove_stores as remove};

pub(super) fn wait(pause: Duration) -> Receiver<()> {
    crate::counted::sleep_under("webkit-store-removal", pause)
}
