use crate::control_doorbell::Grant;
use crate::control_peer::{ControlPeer, PeerToken, Policy};

pub(crate) fn refused() {}

pub(crate) fn own_launch(_: &Policy, _: &ControlPeer, token: &PeerToken) -> Option<Grant> {
    crate::control_peer::launched_from_ardia(token).then(|| Grant {
        instance: true,
        launch_only: true,
        ..Grant::default()
    })
}
