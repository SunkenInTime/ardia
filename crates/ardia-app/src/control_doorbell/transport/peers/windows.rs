use crate::control_peer::{self, PeerToken};

pub trait PeerSource: Send + Sync {
    fn alive(&self, token: &PeerToken) -> bool;
}

pub(in crate::control_doorbell) struct SystemPeers;

impl PeerSource for SystemPeers {
    fn alive(&self, token: &PeerToken) -> bool {
        control_peer::alive(token)
    }
}
