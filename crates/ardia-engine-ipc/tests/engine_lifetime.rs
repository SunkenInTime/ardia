#[path = "common/relaunch.rs"]
mod relaunch;

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use ardia_engine_ipc::process::{EngineChannel, engine_side_channel};
use ardia_engine_ipc::{EngineEpoch, EngineProcess};

const DEADLINE: Duration = Duration::from_secs(20);
const ORPHAN_LIMIT: Duration = Duration::from_secs(60);
const DEAF_ENGINE_ROLE: &str = "ARDIA_ENGINE_IPC_TEST_DEAF_ENGINE";
const BRIEF_ENGINE_ROLE: &str = "ARDIA_ENGINE_IPC_TEST_BRIEF_ENGINE";
const SHELL_ROLE: &str = "ARDIA_ENGINE_IPC_TEST_SHELL";
const ENGINE_IS_UP: &str = "deaf engine is up";

fn launched_as(role: &str) -> bool {
    std::env::var_os(role).is_some()
}

fn start_engine(test: &str, role: &str) -> (EngineProcess, EngineChannel) {
    let spawned = EngineProcess::spawn(&relaunch::this_binary_as(test, role), EngineEpoch(1));
    assert!(spawned.is_ok(), "{:?}", spawned.as_ref().err());
    let Ok(engine) = spawned else {
        unreachable!("checked above")
    };
    engine
}

#[test]
fn deaf_engine_child() {
    if !launched_as(DEAF_ENGINE_ROLE) {
        return;
    }
    let channel = engine_side_channel();
    assert!(channel.is_ok(), "{:?}", channel.as_ref().err());
    eprintln!("{ENGINE_IS_UP}");
    thread::sleep(ORPHAN_LIMIT);
    std::process::exit(3);
}

#[test]
fn brief_engine_child() {
    if !launched_as(BRIEF_ENGINE_ROLE) {
        return;
    }
    let read = engine_side_channel().and_then(|mut channel| channel.reader.read(&mut [0]));
    std::process::exit(if read.is_ok() { 0 } else { 2 });
}

#[test]
fn shell_child() {
    if !launched_as(SHELL_ROLE) {
        return;
    }
    let _engine = start_engine("deaf_engine_child", DEAF_ENGINE_ROLE);
    thread::sleep(ORPHAN_LIMIT);
    std::process::exit(3);
}

#[test]
fn the_supervising_thread_is_woken_when_the_engine_exits() {
    let (mut engine, mut channel) = start_engine("brief_engine_child", BRIEF_ENGINE_ROLE);
    assert!(!engine.has_exited());
    assert!(
        channel
            .writer
            .write_all(b"x")
            .and_then(|()| channel.writer.flush())
            .is_ok()
    );
    let begin = Instant::now();
    while !engine.has_exited() && begin.elapsed() < DEADLINE {
        thread::park_timeout(DEADLINE.saturating_sub(begin.elapsed()));
    }
    assert!(
        begin.elapsed() < DEADLINE,
        "nothing woke the supervising thread when the engine exited"
    );
    assert!(engine.has_exited());
    let torn_down = engine.kill_tree();
    assert!(torn_down.is_ok(), "{torn_down:?}");
}

#[derive(Clone, Copy, Debug)]
enum Step {
    EngineExits,
    ExitIsSeen,
    TearDown,
}

#[test]
fn every_order_of_exit_and_teardown_ends_with_the_exit_known_and_nothing_failing() {
    let steps = [Step::EngineExits, Step::ExitIsSeen, Step::TearDown];
    for first in steps {
        for second in steps {
            for third in steps {
                let order = [first, second, third];
                let (mut engine, mut channel) =
                    start_engine("brief_engine_child", BRIEF_ENGINE_ROLE);
                let mut ending = false;
                for step in order {
                    match step {
                        Step::EngineExits => {
                            let asked = channel.writer.write_all(b"x");
                            assert!(asked.is_ok() || ending, "{order:?}: {asked:?}");
                            ending = true;
                        }
                        Step::ExitIsSeen if ending => {
                            let begin = Instant::now();
                            while !engine.has_exited() && begin.elapsed() < DEADLINE {
                                thread::park_timeout(DEADLINE.saturating_sub(begin.elapsed()));
                            }
                            assert!(engine.has_exited(), "{order:?}");
                        }
                        Step::ExitIsSeen => assert!(!engine.has_exited(), "{order:?}"),
                        Step::TearDown => {
                            let torn_down = engine.kill_tree();
                            assert!(torn_down.is_ok(), "{order:?}: {torn_down:?}");
                            assert!(engine.has_exited(), "{order:?}");
                            ending = true;
                        }
                    }
                }
            }
        }
    }
}

fn lines_until_every_writer_is_gone(from: impl Read + Send + 'static) -> Receiver<String> {
    let (lines, received) = channel();
    thread::spawn(move || {
        for line in BufReader::new(from).lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                return;
            }
        }
    });
    received
}

#[test]
fn a_killed_shell_takes_an_engine_that_ignores_its_channel_with_it() {
    let launch = relaunch::this_binary_as("shell_child", SHELL_ROLE);
    let shell = Command::new(&launch.program)
        .args(&launch.args)
        .envs(launch.envs.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    assert!(shell.is_ok(), "{:?}", shell.as_ref().err());
    let Ok(mut shell) = shell else { return };
    let Some(stderr) = shell.stderr.take() else {
        unreachable!("stderr is piped")
    };
    let lines = lines_until_every_writer_is_gone(stderr);
    let mut up = false;
    while let Ok(line) = lines.recv_timeout(DEADLINE) {
        up = line.contains(ENGINE_IS_UP);
        if up {
            break;
        }
    }
    let killed = shell.kill().and_then(|()| shell.wait());
    assert!(up, "the engine never came up");
    assert!(killed.is_ok(), "{killed:?}");
    let begin = Instant::now();
    let ended = loop {
        match lines.recv_timeout(DEADLINE.saturating_sub(begin.elapsed())) {
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => break true,
            Err(RecvTimeoutError::Timeout) => break false,
        }
    };
    assert!(ended, "the engine outlived its killed shell");
}
