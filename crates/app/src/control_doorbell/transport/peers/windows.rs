use crate::control_peer::{self, ControlPeer, PeerToken};
use crate::ipc::socket::Pipe;

pub trait PeerSource: Send + Sync {
    fn identify(&self, pipe: &Pipe) -> Option<(ControlPeer, PeerToken)>;
    fn alive(&self, token: &PeerToken) -> bool;
}

pub(in crate::control_doorbell) struct SystemPeers;

impl PeerSource for SystemPeers {
    fn identify(&self, pipe: &Pipe) -> Option<(ControlPeer, PeerToken)> {
        let token = control_peer::peer_token(pipe)?;
        let peer = control_peer::resolve(&token, &|| pipe.peer_left());
        Some((peer, token))
    }

    fn alive(&self, token: &PeerToken) -> bool {
        control_peer::alive(token)
    }
}
