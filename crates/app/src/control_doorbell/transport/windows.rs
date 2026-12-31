use super::IpcTransport;
use crate::control_doorbell::Grant;
use crate::ipc::socket::{Pipe, hang_up};

pub(in crate::control_doorbell) type Stream = Pipe;

pub(in crate::control_doorbell) fn client(pipe: &Stream) -> &Stream {
    pipe
}

pub(in crate::control_doorbell) fn same_user_grant(pipe: &Stream) -> Grant {
    Grant {
        instance: crate::control_peer::peer_token(pipe)
            .is_some_and(|token| crate::control_peer::launched_from_ardia(&token)),
        ..Grant::default()
    }
}

pub(in crate::control_doorbell) struct PeerHandle(Pipe);

impl PeerHandle {
    pub(in crate::control_doorbell) fn capture(pipe: &Stream) -> std::io::Result<Self> {
        Ok(Self(pipe.clone()))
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

#[cfg(test)]
impl PeerHandle {
    pub(in crate::control_doorbell) fn pair() -> (Self, Self) {
        let (ours, theirs) = crate::ipc::socket::tests::connected_pair();
        (Self(ours), Self(theirs))
    }
}
