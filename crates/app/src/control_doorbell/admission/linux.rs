use crate::control_doorbell::Grant;
use crate::control_peer::{ControlPeer, PeerToken, Policy};

const LAUNCH_ONLY_ADMISSIONS: &str = "control_launch_only_admissions";
const LINUX_PEER_REFUSALS: &str = "control_linux_peer_refusals";

pub(crate) fn refused() {
    telemetry::counts::count(LINUX_PEER_REFUSALS);
}

pub(crate) fn own_launch(policy: &Policy, peer: &ControlPeer, token: &PeerToken) -> Option<Grant> {
    let allowed = token.belongs_to_current_user()
        && peer.path.as_deref().is_some_and(|path| {
            policy.own_code.as_ref().and_then(|own| own.path.as_deref()) == Some(path)
                || policy.own_executable.as_deref().is_some_and(|own| {
                    crate::control_peer::launched_from_own_install(own, path)
                        || crate::control_peer::same_appimage_browser(own, peer, token)
                })
        });
    if allowed {
        telemetry::counts::count(LAUNCH_ONLY_ADMISSIONS);
    }
    allowed.then(|| Grant {
        instance: true,
        launch_only: true,
        ..Grant::default()
    })
}
