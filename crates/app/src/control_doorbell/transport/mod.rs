#[cfg_attr(unix, path = "peers/unix.rs")]
#[cfg_attr(windows, path = "peers/windows.rs")]
mod peers;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub use peers::PeerSource;
pub(super) use peers::SystemPeers;
#[cfg(unix)]
pub(super) use unix::{PeerHandle, Stream, client, same_user_grant};
#[cfg(unix)]
pub use unix::{peer_hung_up, peer_left};
#[cfg(windows)]
pub(super) use windows::{PeerHandle, Stream, client, same_user_grant};

pub(super) trait IpcTransport {
    const FULL_CODE: &'static str = "refused";
    const CONNECTION_TOKENS_ONLY: bool;
    const DETACH_ON_STOP: bool;

    fn left(&self) -> bool;
    fn hung_up(&self) -> bool;
    fn hang_up(&self);
}
