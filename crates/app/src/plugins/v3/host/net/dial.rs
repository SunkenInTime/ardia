use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{MAX_PENDING_DIALS, SOCKET_POLL, WRITE_TIMEOUT, WS_CLOSED};

pub(super) fn time_left(deadline: Instant) -> Result<Duration, String> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
        .ok_or_else(|| "connecting timed out".to_owned())
}

enum Waited<T> {
    Got(T),
    TimedOut,
    Canceled,
}

fn wait_for<T>(
    answer: &std::sync::mpsc::Receiver<T>,
    deadline: Instant,
    canceled: &dyn Fn() -> bool,
) -> Waited<T> {
    loop {
        if canceled() {
            return Waited::Canceled;
        }
        let Ok(left) = time_left(deadline) else {
            return Waited::TimedOut;
        };
        match answer.recv_timeout(left.min(SOCKET_POLL)) {
            Ok(value) => return Waited::Got(value),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Waited::TimedOut,
        }
    }
}

struct DialSlot(Arc<AtomicUsize>);

impl Drop for DialSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn claim_dial_slot(in_flight: &Arc<AtomicUsize>) -> Result<DialSlot, String> {
    in_flight
        .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
            (current < MAX_PENDING_DIALS).then_some(current + 1)
        })
        .map_err(|_| "too many network connections are still starting".to_owned())?;
    Ok(DialSlot(Arc::clone(in_flight)))
}

fn resolve(
    host: &str,
    port: u16,
    deadline: Instant,
    in_flight: &Arc<AtomicUsize>,
    canceled: &dyn Fn() -> bool,
) -> Result<Vec<SocketAddr>, String> {
    if canceled() {
        return Err(WS_CLOSED.into());
    }
    let slot = claim_dial_slot(in_flight)?;
    let (found, answer) = std::sync::mpsc::sync_channel(1);
    let name = host.to_owned();
    crate::counted::thread_under("ardia-plugin-resolve", crate::counted::token(), move || {
        let _slot = slot;
        let addresses = (name.as_str(), port)
            .to_socket_addrs()
            .map(Iterator::collect::<Vec<SocketAddr>>);
        let _ = found.send(addresses);
    })
    .map_err(|error| format!("couldn't find {host} ({error})"))?;
    match wait_for(&answer, deadline, canceled) {
        Waited::Got(Ok(addresses)) => Ok(addresses),
        Waited::Got(Err(error)) => Err(format!("couldn't find {host} ({error})")),
        Waited::TimedOut => Err(format!("couldn't find {host} in time")),
        Waited::Canceled => Err(WS_CLOSED.into()),
    }
}

fn connect_one(
    address: SocketAddr,
    deadline: Instant,
    in_flight: &Arc<AtomicUsize>,
    canceled: &dyn Fn() -> bool,
    connect: impl FnOnce(&SocketAddr, Duration) -> std::io::Result<TcpStream> + Send + 'static,
) -> Result<std::io::Result<TcpStream>, String> {
    let budget = time_left(deadline)?;
    let slot = claim_dial_slot(in_flight)?;
    let (connected, answer) = std::sync::mpsc::sync_channel(1);
    crate::counted::thread_under("ardia-plugin-dial", crate::counted::token(), move || {
        let _slot = slot;
        let _ = connected.send(connect(&address, budget));
    })
    .map_err(|error| format!("couldn't connect ({error})"))?;
    match wait_for(&answer, deadline, canceled) {
        Waited::Got(outcome) => Ok(outcome),
        Waited::TimedOut => Err("connecting timed out".to_owned()),
        Waited::Canceled => Err(WS_CLOSED.into()),
    }
}

pub(super) fn dial(
    host: &str,
    port: u16,
    deadline: Instant,
    in_flight: &Arc<AtomicUsize>,
    canceled: &dyn Fn() -> bool,
    connect: impl Fn(&SocketAddr, Duration) -> std::io::Result<TcpStream> + Clone + Send + 'static,
) -> Result<TcpStream, String> {
    let addresses = resolve(host, port, deadline, in_flight, canceled)?;
    let mut last = None;
    for address in addresses {
        if canceled() {
            return Err(WS_CLOSED.into());
        }
        match connect_one(address, deadline, in_flight, canceled, connect.clone())? {
            Ok(stream) => {
                if canceled() {
                    let _ = stream.shutdown(Shutdown::Both);
                    return Err(WS_CLOSED.into());
                }
                stream
                    .set_write_timeout(Some(WRITE_TIMEOUT))
                    .map_err(|error| error.to_string())?;
                return Ok(stream);
            }
            Err(error) => last = Some(error),
        }
    }
    Err(match last {
        Some(error) => format!("couldn't connect ({error})"),
        None => format!("couldn't find {host}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    use super::super::{CONNECT_TIMEOUT, HANDSHAKE_TIMEOUT};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn a_canceled_websocket_stops_resolving_and_dialing_at_once() {
        let started = std::time::Instant::now();
        let deadline = started + HANDSHAKE_TIMEOUT;
        let dials = Arc::new(AtomicUsize::new(0));
        assert_eq!(
            resolve("127.0.0.1", 80, deadline, &dials, &|| true)
                .err()
                .as_deref(),
            Some(WS_CLOSED)
        );
        let connect = TcpStream::connect_timeout;
        assert_eq!(
            dial("127.0.0.1", 80, deadline, &dials, &|| true, connect)
                .err()
                .as_deref(),
            Some(WS_CLOSED)
        );
        let saturated = Arc::new(AtomicUsize::new(MAX_PENDING_DIALS));
        assert!(resolve("127.0.0.1", 80, deadline, &saturated, &|| false).is_err());
        assert!(dial("127.0.0.1", 80, deadline, &saturated, &|| false, connect).is_err());
        let connecting = Arc::new(AtomicBool::new(false));
        let ready = Arc::clone(&connecting);
        let (blocked, release) = std::sync::mpsc::sync_channel(0);
        let dialing = Instant::now();
        let result = dial(
            "127.0.0.1",
            80,
            dialing + CONNECT_TIMEOUT,
            &dials,
            &|| connecting.load(Ordering::Acquire),
            move |_, _| {
                ready.store(true, Ordering::Release);
                let _ = blocked.send(());
                Err(std::io::ErrorKind::Interrupted.into())
            },
        );
        drop(release);
        assert_eq!(result.unwrap_err(), WS_CLOSED);
        assert!(
            dialing.elapsed() < Duration::from_secs(2),
            "dialing kept going for {:?} after it was canceled",
            dialing.elapsed()
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
