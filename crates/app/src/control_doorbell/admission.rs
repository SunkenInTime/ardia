use std::sync::atomic::Ordering;

use super::transport::{Stream, client, same_user_grant};
use super::*;
use crate::control_peer::Verdict;

use crate::platform::doorbell_admission as platform;

impl AppCoordinator {
    pub fn admit_control_peer(
        &self,
        connection: u64,
        stream: &Stream,
        stop: &AtomicBool,
    ) -> Result<Grant, Option<Refused>> {
        let policy = self.control_policy();
        let gate = self.control_gate();
        let instance = Grant {
            instance: true,
            ..Grant::default()
        };
        if policy.same_user_is_enough {
            return self.register_stream(&gate, connection, same_user_grant(stream), stream);
        }
        let peers = gate.peers.lock().clone();
        let Some((peer, token)) = peers.identify(client(stream)) else {
            platform::refused();
            return Err(None);
        };
        if let Some(grant) = platform::own_launch(&policy, &peer, &token) {
            return self.register_stream(&gate, connection, grant, stream);
        }
        let changing = gate.approvals_changing.lock();
        let now = now_seconds();
        let approvals = self
            .config
            .data_dir
            .as_deref()
            .map(|dir| crate::control_approvals::load(dir, now).entries)
            .unwrap_or_default();
        let key = match policy.verdict(&peer, &approvals, now) {
            Verdict::Ardia | Verdict::SameUser => {
                return self.register_stream(&gate, connection, instance, stream);
            }
            _ if !self.program_control_on() => {
                platform::refused();
                return Err(Some(Outcome::Off.into()));
            }
            Verdict::Approved(key) => {
                let carried_over = peer.approval_key().as_ref() != Some(&key);
                let until = approvals
                    .iter()
                    .find(|a| a.key == key)
                    .and_then(|a| a.until);
                let grant = Grant {
                    key: Some(key),
                    until,
                    ..Grant::default()
                };
                let registered = self.register_stream(&gate, connection, grant, stream);
                if carried_over && registered.is_ok() {
                    telemetry::counts::count(crate::control_peer::APPROVALS_CARRIED_OVER);
                }
                return registered;
            }
            Verdict::Ask(key) => key,
        };
        drop(changing);
        log::info!(
            "control: asking whether {} ({}) may control Ardia",
            peer.name(),
            peer.signed_by()
        );
        let waiting = PeerHandle::capture(stream).ok();
        let (ring, admitted) =
            self.ring_unless_stopped(&gate, connection, waiting, stop, (&peer, key, token))?;
        match ring {
            Ring::Refused(outcome) => return Err(Some(Refused::hearing(outcome, &peer))),
            Ring::Joined(_) => {}
            Ring::Asked(question) => self.post(move |me| me.show_question(question)),
        }
        loop {
            match admitted.recv_timeout(TICK) {
                Ok(Admission::Open(grant)) => return Ok(grant),
                Ok(Admission::Refused(outcome)) => {
                    return Err(Some(Refused::hearing(outcome, &peer)));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Some(Outcome::Left.into()));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
            if stop.load(Ordering::Acquire) {
                let mut state = gate.state.lock();
                state.senders.remove(&connection);
                state.waiting_peers.remove(&connection);
                state.live.remove(&connection);
                state.doorbell.leave(connection);
                drop(state);
                self.control_check(&gate, &*peers);
                return Err(Some(Outcome::Stopped.into()));
            }
            self.control_check(&gate, &*peers);
        }
    }

    pub(super) fn ring_unless_stopped(
        &self,
        gate: &ControlGate,
        connection: u64,
        waiting: Option<PeerHandle>,
        stop: &AtomicBool,
        (peer, key, token): (&ControlPeer, Option<String>, PeerToken),
    ) -> Result<(Ring, std::sync::mpsc::Receiver<Admission>), Option<Refused>> {
        let (sender, admitted) = std::sync::mpsc::sync_channel(1);
        let mut state = gate.state.lock();
        if stop.load(Ordering::Acquire) {
            return Err(Some(Outcome::Stopped.into()));
        }
        if !self.program_control_on() {
            telemetry::counts::count("cli_socket_admissions_after_off");
            return Err(Some(Outcome::Off.into()));
        }
        let ring = state
            .doorbell
            .ring(connection, peer, key, token, now_seconds());
        if !matches!(ring, Ring::Refused(_)) {
            state.senders.insert(connection, sender);
            if let Some(waiting) = waiting {
                state.waiting_peers.insert(connection, waiting);
            }
        }
        Ok((ring, admitted))
    }

    pub(super) fn show_question(&self, question: Question) {
        let gate = self.control_gate();
        let steps = {
            let mut state = gate.state.lock();
            if !state.doorbell.open_asks().contains(&question.ask) {
                return;
            }
            state.prompts.asked(question, now_seconds())
        };
        self.run_prompt_steps(steps);
    }

    fn control_check(&self, gate: &ControlGate, peers: &dyn PeerSource) {
        self.prune_left(gate);
        let ended = gate
            .state
            .lock()
            .doorbell
            .check(now_seconds(), |t| peers.alive(t));
        self.deliver(gate, ended);
    }

    fn register_stream(
        &self,
        gate: &ControlGate,
        connection: u64,
        grant: Grant,
        stream: &Stream,
    ) -> Result<Grant, Option<Refused>> {
        let peer = PeerHandle::capture(stream).map_err(|_| None)?;
        self.register_live(gate, connection, grant, peer)
            .map_err(|outcome| Some(outcome.into()))
    }
}
