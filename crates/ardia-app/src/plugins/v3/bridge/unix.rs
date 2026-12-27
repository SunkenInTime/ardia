use std::io::ErrorKind;
use std::net::TcpListener;
use std::ops::ControlFlow;
use std::time::Instant;

pub(super) type Closing = std::io::PipeReader;
pub(super) type Closer = std::io::PipeWriter;

pub(super) fn close_signal() -> std::io::Result<(Closing, Closer)> {
    std::io::pipe()
}

pub(super) fn after_refusal(
    refusal: &std::io::Error,
    listener: &TcpListener,
    closing: &Closing,
    deadline: Option<Instant>,
    pause: impl FnOnce(),
) -> ControlFlow<()> {
    if refusal.kind() == ErrorKind::WouldBlock {
        match wait_for_accept(listener, closing, deadline) {
            Ok(true) => return ControlFlow::Continue(()),
            Ok(false) => return ControlFlow::Break(()),
            Err(error) if temporary(&error) => {}
            Err(_) => return ControlFlow::Break(()),
        }
    }
    pause();
    ControlFlow::Continue(())
}

fn temporary(error: &std::io::Error) -> bool {
    error.kind() == ErrorKind::WouldBlock || error.raw_os_error() == Some(libc::ENOMEM)
}

fn poll_timeout(deadline: Option<Instant>, now: Instant) -> i32 {
    deadline.map_or(-1, |deadline| {
        let nanos = deadline.saturating_duration_since(now).as_nanos();
        nanos.div_ceil(1_000_000).min(i32::MAX as u128) as i32
    })
}

fn wait_for_accept(
    listener: &TcpListener,
    closing: &Closing,
    deadline: Option<Instant>,
) -> std::io::Result<bool> {
    use std::os::fd::AsRawFd;

    let mut fds = [listener.as_raw_fd(), closing.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        let timeout = poll_timeout(deadline, Instant::now());
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if ready >= 0 {
            return Ok(fds[1].revents == 0 && (ready == 0 || fds[0].revents & libc::POLLIN != 0));
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod accept_tests {
    use super::super::{CLOSE_BUDGET, Duration, Ipv4Addr, TcpStream};
    use super::*;

    #[test]
    fn empty_listener_waits_for_accept_or_pipe_close() {
        for code in [libc::EAGAIN, libc::ENOMEM] {
            assert!(temporary(&std::io::Error::from_raw_os_error(code)));
        }
        assert!(!temporary(&std::io::Error::from_raw_os_error(libc::EBADF)));
        let now = Instant::now();
        assert_eq!(poll_timeout(None, now), -1);
        assert_eq!(poll_timeout(Some(now), now), 0);
        assert_eq!(poll_timeout(Some(now + Duration::from_nanos(1)), now), 1);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let (closing, close) = std::io::pipe().unwrap();
        let (send, recv) = std::sync::mpsc::channel();
        let waiter = std::thread::spawn(move || {
            assert!(wait_for_accept(&listener, &closing, None).unwrap());
            let _accepted = listener.accept().unwrap();
            send.send(true).unwrap();
            send.send(wait_for_accept(&listener, &closing, None).unwrap())
                .unwrap();
        });
        let _client = TcpStream::connect(address).unwrap();
        assert!(recv.recv_timeout(CLOSE_BUDGET).unwrap());
        drop(close);
        assert!(!recv.recv_timeout(CLOSE_BUDGET).unwrap());
        waiter.join().unwrap();
    }
}
