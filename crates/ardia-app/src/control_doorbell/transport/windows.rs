use super::IpcTransport;
use crate::ipc::socket::{Pipe, hang_up};

pub(in crate::control_doorbell) struct PeerHandle(Pipe);

impl PeerHandle {
    pub(in crate::control_doorbell) fn capture(pipe: &Pipe) -> std::io::Result<Self> {
        Ok(Self(pipe.clone()))
    }

    #[cfg(test)]
    pub(in crate::control_doorbell) fn pair() -> (Self, Self) {
        let (ours, theirs) = crate::ipc::socket::tests::connected_pair();
        (Self(ours), Self(theirs))
    }
}

impl IpcTransport for PeerHandle {
    const FULL_CODE: &'static str = "busy";
    const CONNECTION_TOKENS_ONLY: bool = true;
    const DETACH_ON_STOP: bool = true;

    fn left(&self) -> bool {
        self.0.peer_left()
    }

    fn hung_up(&self) -> bool {
        self.left()
    }

    fn hang_up(&self) {
        hang_up(&self.0);
    }
}
