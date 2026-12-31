use crate::control_doorbell::Grant;
use crate::control_peer::{ControlPeer, PeerToken, Policy};

pub(crate) fn refused() {}

pub(crate) fn own_launch(_: &Policy, _: &ControlPeer, _: &PeerToken) -> Option<Grant> {
    None
}
