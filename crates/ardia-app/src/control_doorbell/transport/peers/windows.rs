use std::os::windows::io::RawHandle;

use crate::control_peer::{self, ControlPeer, PeerToken};

pub trait PeerSource: Send + Sync {
    fn identify(&self, handle: RawHandle) -> Option<(ControlPeer, PeerToken)>;
    fn alive(&self, token: &PeerToken) -> bool;
}

pub(in crate::control_doorbell) struct SystemPeers;

impl PeerSource for SystemPeers {
    fn identify(&self, handle: RawHandle) -> Option<(ControlPeer, PeerToken)> {
        let token = control_peer::peer_token(handle)?;
        Some((control_peer::resolve(&token), token))
    }

    fn alive(&self, token: &PeerToken) -> bool {
        control_peer::alive(token)
    }
}
