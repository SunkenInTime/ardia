use std::net::TcpListener;
use std::ops::ControlFlow;
use std::time::Instant;

pub(super) struct Closing;
pub(super) struct Closer;

pub(super) fn close_signal() -> std::io::Result<(Closing, Closer)> {
    Ok((Closing, Closer))
}

pub(super) fn after_refusal(
    _: &std::io::Error,
    _: &TcpListener,
    _: &Closing,
    _: Option<Instant>,
    pause: impl FnOnce(),
) -> ControlFlow<()> {
    pause();
    ControlFlow::Continue(())
}
