use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use super::{Outbox, Outgoing};

pub(super) fn wait_outgoing_slice(
    outgoing: &Receiver<Outgoing>,
    outbox: &mut Outbox,
    timeout: Duration,
    want_write: bool,
) {
    let slice = if want_write {
        timeout.min(Duration::from_millis(10))
    } else {
        timeout
    };
    if outbox.buffered.is_some() {
        std::thread::park_timeout(slice);
        return;
    }
    match outgoing.recv_timeout(slice) {
        Ok(next) => outbox.buffered = Some(next),
        Err(RecvTimeoutError::Disconnected) => {
            outbox.buffered = Some(Outgoing::Close);
        }
        Err(RecvTimeoutError::Timeout) => {}
    }
}
