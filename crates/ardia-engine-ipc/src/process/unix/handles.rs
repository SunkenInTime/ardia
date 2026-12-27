use std::io::{self, IoSlice, IoSliceMut};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};

use ardia_platform::process::{RECEIVE_HANDLES_FLAGS, SEND_HANDLES_FLAGS};

pub const MAX_PASSED: usize = 4;
const FD_BYTES: usize = std::mem::size_of::<RawFd>();
const CONTROL_WORDS: usize = 272;

type Control = [u64; CONTROL_WORDS];

fn invalid(problem: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, problem)
}

pub fn send_with_handles(
    socket: BorrowedFd<'_>,
    bytes: &[u8],
    handles: &[BorrowedFd<'_>],
) -> io::Result<usize> {
    if bytes.is_empty() {
        return Err(invalid("handles travel with at least one byte"));
    }
    if handles.is_empty() || handles.len() > MAX_PASSED {
        return Err(invalid("a message carries one to four handles"));
    }
    send(socket, bytes, handles)
}

fn send(socket: BorrowedFd<'_>, bytes: &[u8], handles: &[BorrowedFd<'_>]) -> io::Result<usize> {
    let payload = u32::try_from(std::mem::size_of_val(handles)).map_err(io::Error::other)?;
    let mut control: Control = [0; CONTROL_WORDS];
    let mut slices = [IoSlice::new(bytes)];
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = slices.as_mut_ptr().cast();
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = unsafe { libc::CMSG_SPACE(payload) } as _;
    unsafe {
        let header = libc::CMSG_FIRSTHDR(&message);
        if header.is_null() {
            return Err(invalid("the control buffer has no room for a handle"));
        }
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(payload) as _;
        let slots = libc::CMSG_DATA(header).cast::<RawFd>();
        for (at, handle) in handles.iter().enumerate() {
            slots.add(at).write_unaligned(handle.as_raw_fd());
        }
    }
    retrying(|| unsafe { libc::sendmsg(socket.as_raw_fd(), &message, SEND_HANDLES_FLAGS) })
}

pub fn receive_with_handles(
    socket: BorrowedFd<'_>,
    bytes: &mut [u8],
) -> io::Result<(usize, Vec<OwnedFd>)> {
    if bytes.is_empty() {
        return Err(invalid("handles travel with at least one byte"));
    }
    let mut control: Control = [0; CONTROL_WORDS];
    let mut slices = [IoSliceMut::new(bytes)];
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = slices.as_mut_ptr().cast();
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = std::mem::size_of::<Control>() as _;
    let length = retrying(|| unsafe {
        libc::recvmsg(socket.as_raw_fd(), &mut message, RECEIVE_HANDLES_FLAGS)
    })?;
    let handles = unsafe { take_handles(&message) };
    if message.msg_flags & libc::MSG_CTRUNC != 0 || handles.len() > MAX_PASSED {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the engine channel carried more handles than one message may",
        ));
    }
    for handle in &handles {
        if unsafe { libc::fcntl(handle.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok((length, handles))
}

unsafe fn take_handles(message: &libc::msghdr) -> Vec<OwnedFd> {
    let mut handles = Vec::new();
    unsafe {
        let mut header = libc::CMSG_FIRSTHDR(message);
        while !header.is_null() {
            if (*header).cmsg_level == libc::SOL_SOCKET && (*header).cmsg_type == libc::SCM_RIGHTS {
                let length: usize = (*header).cmsg_len as _;
                let count = length.saturating_sub(libc::CMSG_LEN(0) as usize) / FD_BYTES;
                let slots = libc::CMSG_DATA(header).cast::<RawFd>();
                for at in 0..count {
                    handles.push(OwnedFd::from_raw_fd(slots.add(at).read_unaligned()));
                }
            }
            header = libc::CMSG_NXTHDR(message, header);
        }
    }
    handles
}

fn retrying(mut call: impl FnMut() -> isize) -> io::Result<usize> {
    loop {
        if let Ok(length) = usize::try_from(call()) {
            return Ok(length);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::{Read, Write};
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use super::*;

    const LEAKED_AFTER: Duration = Duration::from_secs(5);

    fn pair() -> (UnixStream, UnixStream) {
        let pair = UnixStream::pair();
        assert!(pair.is_ok(), "{:?}", pair.as_ref().err());
        let Ok(pair) = pair else {
            unreachable!("checked above")
        };
        pair
    }

    fn passed_ends(count: usize) -> (Vec<UnixStream>, Vec<UnixStream>) {
        let (kept, passed): (Vec<_>, Vec<_>) = (0..count).map(|_| pair()).unzip();
        for end in &kept {
            assert!(end.set_read_timeout(Some(LEAKED_AFTER)).is_ok());
        }
        (kept, passed)
    }

    fn every_copy_is_closed(kept: &mut [UnixStream]) -> bool {
        kept.iter_mut()
            .all(|end| matches!(end.read(&mut [0]), Ok(0)))
    }

    fn a_copy_is_still_open(end: &mut UnixStream) -> bool {
        assert!(end.set_nonblocking(true).is_ok());
        let read = end.read(&mut [0]);
        assert!(end.set_nonblocking(false).is_ok());
        matches!(read, Err(error) if error.kind() == io::ErrorKind::WouldBlock)
    }

    #[test]
    fn handles_arrive_in_order_beside_their_bytes_and_close_with_their_owner() {
        for count in 1..=MAX_PASSED {
            let (shell, engine) = pair();
            let (mut kept, passed) = passed_ends(count);
            let borrowed: Vec<_> = passed.iter().map(AsFd::as_fd).collect();
            assert!(matches!(
                send_with_handles(engine.as_fd(), b"frame", &borrowed),
                Ok(5)
            ));
            drop(borrowed);
            drop(passed);
            let mut bytes = [0; 16];
            let received = receive_with_handles(shell.as_fd(), &mut bytes);
            assert!(received.is_ok(), "{:?}", received.as_ref().err());
            let Ok((length, handles)) = received else {
                return;
            };
            assert_eq!(&bytes[..length], b"frame");
            assert_eq!(handles.len(), count);
            for (at, (end, handle)) in kept.iter_mut().zip(handles).enumerate() {
                let flags = unsafe { libc::fcntl(handle.as_raw_fd(), libc::F_GETFD) };
                assert_eq!(flags & libc::FD_CLOEXEC, libc::FD_CLOEXEC);
                let mark = [u8::try_from(at).unwrap_or(u8::MAX)];
                assert!(UnixStream::from(handle).write_all(&mark).is_ok());
                let mut heard = [u8::MAX; 1];
                assert!(end.read_exact(&mut heard).is_ok());
                assert_eq!(heard, mark);
            }
            assert!(every_copy_is_closed(&mut kept));
        }
    }

    #[test]
    fn every_handle_count_and_buffer_size_ends_with_one_owner_each_or_none() {
        const FRAME: &[u8] = b"frame";
        for count in 1..=64 {
            for room in 1..=FRAME.len() + 1 {
                for cut_short in [false, true] {
                    let (shell, engine) = pair();
                    let (mut kept, passed) = passed_ends(1);
                    let borrowed = vec![passed[0].as_fd(); count];
                    let sent = send(engine.as_fd(), FRAME, &borrowed);
                    assert!(matches!(sent, Ok(5)), "{count}: {sent:?}");
                    drop(borrowed);
                    drop(passed);
                    if cut_short {
                        drop(engine);
                    }
                    let mut bytes = vec![0; room];
                    let received = receive_with_handles(shell.as_fd(), &mut bytes);
                    if count > MAX_PASSED {
                        assert_eq!(
                            received.err().map(|error| error.kind()),
                            Some(io::ErrorKind::InvalidData)
                        );
                    } else {
                        let Ok((length, handles)) = received else {
                            unreachable!("{count} handles fit in one message")
                        };
                        assert_eq!(&bytes[..length], &FRAME[..room.min(FRAME.len())]);
                        let owners: BTreeSet<_> = handles.iter().map(AsRawFd::as_raw_fd).collect();
                        assert_eq!(owners.len(), count);
                        assert!(a_copy_is_still_open(&mut kept[0]));
                    }
                    assert!(
                        every_copy_is_closed(&mut kept),
                        "{count} in {room} bytes leaked"
                    );
                }
            }
        }
    }

    #[test]
    fn plain_bytes_and_a_closed_channel_carry_no_handles() {
        let (shell, mut engine) = pair();
        assert!(engine.write_all(b"plain").is_ok());
        let mut bytes = [0; 8];
        let plain = receive_with_handles(shell.as_fd(), &mut bytes);
        assert!(matches!(&plain, Ok((5, handles)) if handles.is_empty()));
        drop(engine);
        let closed = receive_with_handles(shell.as_fd(), &mut bytes);
        assert!(matches!(&closed, Ok((0, handles)) if handles.is_empty()));
    }

    #[test]
    fn a_send_outside_the_limits_never_reaches_the_socket() {
        let (shell, engine) = pair();
        let handle = shell.as_fd();
        for (bytes, handles) in [
            (&b""[..], vec![handle]),
            (&b"x"[..], vec![]),
            (&b"x"[..], vec![handle; MAX_PASSED + 1]),
        ] {
            let sent = send_with_handles(engine.as_fd(), bytes, &handles);
            assert_eq!(
                sent.err().map(|error| error.kind()),
                Some(io::ErrorKind::InvalidInput)
            );
        }
    }
}
