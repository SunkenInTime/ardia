use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use crate::{EngineEpoch, EngineLaunch, EngineProcess};

const DEADLINE: Duration = Duration::from_secs(20);

#[test]
fn a_tree_whose_leader_died_is_gone_only_after_its_last_member() {
    let spawned = EngineProcess::spawn(&EngineLaunch::new("/bin/cat"), EngineEpoch::FIRST);
    assert!(spawned.is_ok(), "{:?}", spawned.as_ref().err());
    let Ok((mut engine, channel)) = spawned else {
        return;
    };
    let group = libc::pid_t::try_from(engine.id()).unwrap_or_default();
    assert!(group > 0);
    let member = Command::new("/bin/sleep")
        .arg("600")
        .process_group(group)
        .spawn();
    assert!(member.is_ok(), "{:?}", member.as_ref().err());
    let Ok(mut member) = member else { return };
    let reaper = thread::spawn(move || member.wait());

    drop(channel);
    let begin = Instant::now();
    while !engine.has_exited() && begin.elapsed() < DEADLINE {
        thread::park_timeout(DEADLINE.saturating_sub(begin.elapsed()));
    }
    assert!(engine.has_exited());
    assert!(matches!(engine.tree.is_empty(&engine.child), Ok(false)));
    assert_eq!(engine.kill_tree(), Ok(()));
    assert!(matches!(engine.tree.is_empty(&engine.child), Ok(true)));
    let ended = reaper.join();
    assert!(
        matches!(&ended, Ok(Ok(status)) if status.signal() == Some(libc::SIGKILL)),
        "{ended:?}"
    );
}
