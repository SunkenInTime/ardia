use std::io;
use std::thread;
use std::time::Duration;

use super::{DyingTree, KillTree, Teardown, TeardownError, end};
use crate::{EngineEpoch, EngineLaunch, EngineProcess};

const IDLE_ENGINE_ROLE: &str = "ARDIA_ENGINE_IPC_TEST_IDLE_ENGINE";
const LONGER_THAN_ANY_TEST: Duration = Duration::from_secs(120);
pub(crate) const REFUSED: TeardownError =
    TeardownError::KillRefused(io::ErrorKind::PermissionDenied);

#[test]
fn idle_engine_child() {
    if std::env::var_os(IDLE_ENGINE_ROLE).is_some() {
        thread::sleep(LONGER_THAN_ANY_TEST);
        std::process::exit(3);
    }
}

pub(crate) fn idle_engine() -> EngineLaunch {
    let mut launch = EngineLaunch::new(std::env::current_exe().unwrap_or_default());
    launch.args = [
        "--exact",
        "teardown::tests::idle_engine_child",
        "--nocapture",
        "--test-threads=1",
        "--quiet",
    ]
    .into_iter()
    .map(Into::into)
    .collect();
    launch.envs.push((IDLE_ENGINE_ROLE.into(), "1".into()));
    launch
}

pub(crate) fn refused_teardown() -> Teardown {
    let spawned = EngineProcess::spawn(&idle_engine(), EngineEpoch::FIRST);
    assert!(spawned.is_ok(), "{:?}", spawned.as_ref().err());
    let Ok((process, _channel)) = spawned else {
        unreachable!("checked above")
    };
    let mut refuse: KillTree = Box::new(|_, _| Err(REFUSED));
    Teardown::of(process, &mut refuse)
}

pub(crate) fn really_kill() -> KillTree {
    Box::new(EngineProcess::kill_tree_within)
}

#[test]
fn a_refused_teardown_keeps_its_error_until_the_tree_is_gone() {
    let teardown = refused_teardown();
    assert_eq!(teardown.outcome(), Err(REFUSED));
    assert_eq!(teardown.wait_until_gone(really_kill(), || true), Ok(()));
}

#[test]
fn a_teardown_nobody_saw_is_never_reported_as_done() {
    let teardown = Teardown::new(Some(TeardownError::SupervisorPanicked), None);
    assert_eq!(
        teardown.wait_until_gone(really_kill(), || true),
        Err(TeardownError::SupervisorPanicked)
    );
}

#[derive(Clone, Copy, Debug)]
enum Answer {
    YesAfter(u32),
    Unreadable,
}

impl Answer {
    fn at(self, now: u32) -> io::Result<bool> {
        match self {
            Answer::YesAfter(moment) => Ok(now >= moment),
            Answer::Unreadable => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ScriptedTree {
    refuses: bool,
    reaped: Answer,
    empty: Answer,
    patience: u32,
    now: u32,
    signals: u32,
}

impl DyingTree for ScriptedTree {
    fn signal(&mut self) -> io::Result<()> {
        self.signals += 1;
        if self.refuses {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    fn leader_is_reaped(&mut self) -> io::Result<bool> {
        assert_eq!(self.signals, 1, "reaped before the tree was signalled");
        self.reaped.at(self.now)
    }

    fn is_empty(&mut self) -> io::Result<bool> {
        let reaped = self.reaped.at(self.now);
        assert!(
            matches!(reaped, Ok(true)),
            "a leader that isn't reaped still counts as a member"
        );
        self.empty.at(self.now)
    }

    fn wait_a_moment(&mut self) -> bool {
        let waits = self.now < self.patience;
        self.now += u32::from(waits);
        waits
    }
}

fn expected(tree: &ScriptedTree) -> Result<(), TeardownError> {
    for answer in [tree.reaped, tree.empty] {
        match answer {
            Answer::Unreadable => {
                return Err(TeardownError::Unverifiable(io::ErrorKind::InvalidData));
            }
            Answer::YesAfter(moment) if moment > tree.patience => {
                return Err(if tree.refuses {
                    REFUSED
                } else {
                    TeardownError::StillRunning
                });
            }
            Answer::YesAfter(_) => {}
        }
    }
    Ok(())
}

#[test]
fn a_teardown_succeeds_only_when_every_process_is_seen_to_be_gone() {
    let answers = [
        Answer::YesAfter(0),
        Answer::YesAfter(1),
        Answer::YesAfter(2),
        Answer::YesAfter(3),
        Answer::Unreadable,
    ];
    for refuses in [false, true] {
        for reaped in answers {
            for empty in answers {
                for patience in 0..3 {
                    let script = ScriptedTree {
                        refuses,
                        reaped,
                        empty,
                        patience,
                        now: 0,
                        signals: 0,
                    };
                    assert_eq!(end(&mut script.clone()), expected(&script), "{script:?}");
                }
            }
        }
    }
}
