use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, TryRecvError};

use super::*;

const PROGRAMS: [u64; 2] = [1, 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Now {
    Out,
    Waiting,
    Once,
    Approved { live: bool },
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Ring(usize),
    Leave(usize),
    Notice(usize),
    AllowOnce,
    AllowHalfHour,
    Deny,
    TimePasses,
    Revoke,
    TurnOff,
    TurnOffWhileSaving,
    BeginStop,
    EndAsks,
    StopWhileSaving,
}

const STEPS: [Step; 16] = [
    Step::Ring(0),
    Step::Ring(1),
    Step::Leave(0),
    Step::Leave(1),
    Step::Notice(0),
    Step::Notice(1),
    Step::AllowOnce,
    Step::AllowHalfHour,
    Step::Deny,
    Step::TimePasses,
    Step::Revoke,
    Step::TurnOff,
    Step::TurnOffWhileSaving,
    Step::BeginStop,
    Step::EndAsks,
    Step::StopWhileSaving,
];

#[derive(Clone, Debug)]
struct Expected {
    now: [Now; 2],
    keyed: [bool; 2],
    asks: Vec<usize>,
    paused: bool,
    on: bool,
    stopping: bool,
}

impl Expected {
    fn new(keyed: [bool; 2]) -> Self {
        Self {
            now: [Now::Out; 2],
            keyed,
            asks: Vec::new(),
            paused: false,
            on: true,
            stopping: false,
        }
    }

    fn possible(&self, step: Step) -> bool {
        let first_is_keyed = self.asks.first().is_some_and(|&at| self.keyed[at]);
        match step {
            Step::Ring(at) => self.now[at] == Now::Out,
            Step::Leave(at) | Step::Notice(at) => !matches!(self.now[at], Now::Out | Now::Ended),
            Step::AllowOnce | Step::AllowHalfHour | Step::Deny => !self.asks.is_empty(),
            Step::TimePasses | Step::Revoke => true,
            Step::TurnOff => self.on,
            Step::TurnOffWhileSaving => self.on && first_is_keyed,
            Step::BeginStop => !self.stopping,
            Step::EndAsks => self.stopping,
            Step::StopWhileSaving => !self.stopping && first_is_keyed,
        }
    }

    fn end_asks(&mut self, which: impl Fn(&Self, usize) -> bool) {
        for at in std::mem::take(&mut self.asks) {
            if which(self, at) {
                self.now[at] = Now::Ended;
            } else {
                self.asks.push(at);
            }
        }
    }

    fn end_open(&mut self, which: impl Fn(Now) -> bool) {
        for now in &mut self.now {
            if matches!(now, Now::Once | Now::Approved { .. }) && which(*now) {
                *now = Now::Ended;
            }
        }
    }

    fn refuse_like(&mut self, first: usize) {
        self.end_asks(|me, at| at == first || (me.keyed[first] && me.keyed[at]));
        self.paused |= self.keyed[first];
    }

    fn turn_off(&mut self) {
        self.on = false;
        self.paused = false;
        self.end_asks(|_, _| true);
        self.end_open(|_| true);
    }

    fn stop(&mut self) {
        self.stopping = true;
        self.paused = false;
        self.end_asks(|_, _| true);
    }

    fn take(&mut self, step: Step) {
        match step {
            Step::Ring(at) => {
                let let_in = !self.stopping && self.on && !(self.keyed[at] && self.paused);
                self.now[at] = if let_in { Now::Waiting } else { Now::Ended };
                if let_in {
                    self.asks.push(at);
                }
            }
            Step::Leave(at) => {
                self.asks.retain(|&asked| asked != at);
                self.now[at] = Now::Ended;
            }
            Step::Notice(at) => {
                if self.now[at] == (Now::Approved { live: false }) {
                    self.now[at] = Now::Ended;
                }
            }
            Step::AllowOnce => {
                let at = self.asks.remove(0);
                self.now[at] = Now::Once;
            }
            Step::AllowHalfHour => {
                let first = self.asks[0];
                if !self.keyed[first] {
                    return self.take(Step::AllowOnce);
                }
                for at in std::mem::take(&mut self.asks) {
                    if self.keyed[at] {
                        self.now[at] = Now::Approved { live: true };
                    } else {
                        self.asks.push(at);
                    }
                }
                for now in &mut self.now {
                    if let Now::Approved { live } = now {
                        *live = true;
                    }
                }
            }
            Step::Deny => self.refuse_like(self.asks[0]),
            Step::TimePasses => {
                self.paused = false;
                while let Some(&first) = self.asks.first() {
                    self.refuse_like(first);
                }
                for now in &mut self.now {
                    if let Now::Approved { live } = now {
                        *live = false;
                    }
                }
            }
            Step::Revoke => self.end_open(|now| now != Now::Once),
            Step::TurnOff | Step::TurnOffWhileSaving => self.turn_off(),
            Step::BeginStop => self.stopping = true,
            Step::EndAsks | Step::StopWhileSaving => self.stop(),
        }
    }
}

struct Real {
    app: Arc<AppCoordinator>,
    gate: Arc<ControlGate>,
    stop: AtomicBool,
    clients: [Option<PeerHandle>; 2],
    heard: [Option<Receiver<Admission>>; 2],
}

fn program(keyed: bool) -> ControlPeer {
    let agent = peer("agent");
    ControlPeer {
        identifier: agent.identifier.filter(|_| keyed),
        ..agent
    }
}

impl Real {
    fn new() -> Self {
        let (app, _) = coordinator_with_control(true);
        let gate = app.control_gate();
        *gate.peers.lock() = Arc::new(AlivePeers);
        Self {
            app,
            gate,
            stop: AtomicBool::new(false),
            clients: [None, None],
            heard: [None, None],
        }
    }

    fn set_control(&self, on: bool) {
        if self.app.program_control_on() != on {
            self.app
                .dispatch_action(state::Action::UpdateSettings {
                    patch: state::settings::SettingsPatch::new().set("cliControl", on),
                    from_sync: false,
                })
                .expect("settings");
        }
    }

    fn start_over(&mut self) {
        self.set_control(true);
        self.app.pump();
        let _ = self.app.take_effects();
        *self.gate.state.lock() = GateState::default();
        self.stop.store(false, Ordering::Release);
        self.clients = [None, None];
        self.heard = [None, None];
    }

    fn turn_off(&self) {
        self.set_control(false);
        self.app.retire_control_programs();
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.app.end_control_asks();
    }

    fn answer(&self, outcome: Outcome, while_saving: impl FnOnce()) {
        let ask = self.gate.state.lock().doorbell.open_asks()[0];
        let save = |_| {
            while_saving();
            Some(Vec::new())
        };
        self.app.settle_with(ask, outcome, save, |_| {});
    }

    fn take(&mut self, step: Step, keyed: [bool; 2]) {
        match step {
            Step::Ring(at) => {
                let (ours, theirs) = PeerHandle::pair();
                self.clients[at] = Some(theirs);
                let program = program(keyed[at]);
                let key = program.approval_key();
                assert_eq!(key.is_some(), keyed[at]);
                let rung = self.app.ring_unless_stopped(
                    &self.gate,
                    PROGRAMS[at],
                    Some(ours),
                    &self.stop,
                    (&program, key, token(at as u32 + 1)),
                );
                if let Ok((Ring::Asked(_) | Ring::Joined(_), heard)) = rung {
                    self.heard[at] = Some(heard);
                }
            }
            Step::Leave(at) => {
                if let Some(client) = self.clients[at].take() {
                    client.hang_up();
                }
                self.app.prune_left(&self.gate);
                self.app.control_closed(PROGRAMS[at]);
                let ended = self
                    .gate
                    .state
                    .lock()
                    .doorbell
                    .check(now_seconds(), |_| true);
                self.app.deliver(&self.gate, ended);
            }
            Step::Notice(at) => {
                self.app.control_connection_live(PROGRAMS[at]);
            }
            Step::AllowOnce => self.answer(Outcome::Once, || {}),
            Step::AllowHalfHour => self.answer(Outcome::HalfHour, || {}),
            Step::Deny => self.answer(Outcome::Deny, || {}),
            Step::TimePasses => {
                let now = now_seconds();
                let ended = {
                    let mut state = self.gate.state.lock();
                    for live in state.live.values_mut() {
                        live.grant.until = live.grant.until.map(|_| now - 1.0);
                    }
                    for ask in state.doorbell.asks.values_mut() {
                        ask.deadline = now - 1.0;
                    }
                    state.doorbell.quiet.clear();
                    state.doorbell.refused_tools.clear();
                    state.doorbell.check(now, |_| true)
                };
                self.app.deliver(&self.gate, ended);
            }
            Step::Revoke => {
                let key = program(true).approval_key().unwrap();
                self.gate.state.lock().retire_key(&key, &mut Vec::new());
            }
            Step::TurnOff => self.turn_off(),
            Step::TurnOffWhileSaving => self.answer(Outcome::HalfHour, || self.turn_off()),
            Step::BeginStop => self.stop.store(true, Ordering::Release),
            Step::EndAsks => self.stop(),
            Step::StopWhileSaving => self.answer(Outcome::HalfHour, || self.stop()),
        }
    }

    fn check(&mut self, expected: &Expected, left: Option<usize>, path: &[Step]) {
        for (at, &id) in PROGRAMS.iter().enumerate() {
            let now = expected.now[at];
            let open = matches!(now, Now::Once | Now::Approved { live: true });
            assert_eq!(self.app.control_may_run(id), open, "{at} {now:?} {path:?}");
            let time = self.app.control_time_left(id);
            match now {
                Now::Approved { live } => {
                    let time = time.expect("a timed approval");
                    assert_eq!(time > Duration::from_secs(60), live, "{path:?}");
                }
                Now::Once => assert_eq!(time, None, "{path:?}"),
                Now::Out | Now::Waiting | Now::Ended => {}
            }
            let Some(heard) = &self.heard[at] else {
                continue;
            };
            let answer = heard.try_recv();
            if now == Now::Waiting {
                assert!(matches!(answer, Err(TryRecvError::Empty)), "{path:?}");
                continue;
            }
            match answer {
                Ok(Admission::Open(_)) => assert!(open, "{at} {path:?}"),
                Ok(Admission::Refused(_)) => assert_eq!(now, Now::Ended, "{at} {path:?}"),
                Err(problem) => {
                    assert_eq!(problem, TryRecvError::Disconnected, "{at} {path:?}");
                    assert_eq!(left, Some(at), "{at} never heard an answer: {path:?}");
                }
            }
            self.heard[at] = None;
        }
        let state = self.gate.state.lock();
        let waiting = expected.asks.len();
        assert_eq!(state.doorbell.open_asks().len(), waiting, "{path:?}");
        assert_eq!(state.doorbell.waiting_count(), waiting, "{path:?}");
        assert_eq!(state.senders.len(), waiting, "{path:?}");
        assert_eq!(state.waiting_peers.len(), waiting, "{path:?}");
    }

    fn seen(&self, expected: &Expected) -> String {
        let now = now_seconds();
        let state = self.gate.state.lock();
        let live: BTreeMap<_, _> = state
            .live
            .iter()
            .map(|(id, live)| {
                let until = live.grant.until.map(|until| until > now);
                (id, (live.retired, live.grant.key.is_some(), until))
            })
            .collect();
        let paused: BTreeMap<_, _> = state
            .doorbell
            .quiet
            .iter()
            .map(|(name, (_, outcome))| (name, format!("{outcome:?}")))
            .collect();
        format!(
            "{live:?} {paused:?} {} {} {expected:?}",
            state.doorbell.refused_tools.len(),
            self.app.program_control_on(),
        )
    }
}

#[test]
fn every_order_of_asking_answering_expiring_and_stopping_only_runs_what_is_allowed_now() {
    let _scope = crate::control_scope::ControlScope::isolated();
    let mut real = Real::new();
    for keyed in [[true, true], [true, false]] {
        let mut seen = HashSet::new();
        let mut taken = HashSet::new();
        let mut reached = HashSet::new();
        let mut open: VecDeque<Vec<Step>> = VecDeque::from([Vec::new()]);
        while let Some(path) = open.pop_front() {
            for step in STEPS {
                let mut expected = Expected::new(keyed);
                for &earlier in &path {
                    expected.take(earlier);
                }
                if !expected.possible(step) {
                    continue;
                }
                let mut next = path.clone();
                next.push(step);
                real.start_over();
                let mut replayed = Expected::new(keyed);
                for (at, &step) in next.iter().enumerate() {
                    real.take(step, keyed);
                    replayed.take(step);
                    let left = match step {
                        Step::Leave(program) => Some(program),
                        _ => None,
                    };
                    real.check(&replayed, left, &next[..=at]);
                }
                taken.insert(step);
                reached.extend(replayed.now.into_iter().enumerate());
                if seen.insert(real.seen(&replayed)) {
                    open.push_back(next);
                }
            }
        }
        assert_eq!(taken.len(), STEPS.len(), "every step was tried");
        for (at, keyed) in keyed.into_iter().enumerate() {
            let phases = reached.iter().filter(|(program, _)| *program == at);
            let every_phase = if keyed { 6 } else { 4 };
            assert_eq!(phases.count(), every_phase, "{at}: {reached:?}");
        }
    }
    real.start_over();
}

#[test]
fn a_question_that_ended_before_it_was_shown_never_appears() {
    let mut real = Real::new();
    for ending in [Step::EndAsks, Step::TurnOff, Step::TimePasses] {
        real.start_over();
        let program = program(true);
        let rung = real.app.ring_unless_stopped(
            &real.gate,
            1,
            None,
            &real.stop,
            (&program, program.approval_key(), token(1)),
        );
        let Ok((ring, _heard)) = rung else {
            panic!("the program rings");
        };
        let question = asked(ring);
        real.take(ending, [true, true]);
        real.app.pump();
        let ask = question.ask;
        real.app.show_question(question.clone());
        assert_eq!(open_questions(&real.app), (None, Vec::new()), "{ending:?}");
        let shown = real.app.take_effects().into_iter().any(|effect| {
            matches!(
                effect,
                crate::coordinator::ShellEffect::AskControlPeer { .. }
            )
        });
        assert!(!shown, "{ending:?}");
        queue_question(&real.app, question);
        end_question(&real.app, ask);
        real.app.answer_control_peer(ask, PromptResult::Chose(None));
        assert_eq!(open_questions(&real.app).0, None, "{ending:?}");
    }
}
