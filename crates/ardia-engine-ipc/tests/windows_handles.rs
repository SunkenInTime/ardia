#![cfg(windows)]

#[path = "common/relaunch.rs"]
mod relaunch;

use std::io::{Read, Write};
use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null;

use ardia_engine_ipc::process::handles::{give_to_engine, take_from_engine};
use ardia_engine_ipc::process::{EngineChannel, engine_side_channel};
use ardia_engine_ipc::{EngineEpoch, EngineProcess};
use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

const ENGINE_ROLE: &str = "ARDIA_ENGINE_IPC_TEST_HANDLE_ENGINE";
const SETTLED: &[u8] = b"settled";

#[test]
fn handle_engine_child() {
    if std::env::var_os(ENGINE_ROLE).is_some() {
        let read = engine_side_channel().and_then(|mut channel| {
            channel.writer.write_all(SETTLED)?;
            channel.reader.read(&mut [0])
        });
        std::process::exit(if read.is_ok() { 0 } else { 2 });
    }
}

fn engine() -> (EngineProcess, EngineChannel) {
    let launch = relaunch::this_binary_as("handle_engine_child", ENGINE_ROLE);
    let spawned = EngineProcess::spawn(&launch, EngineEpoch(1));
    assert!(spawned.is_ok(), "{:?}", spawned.as_ref().err());
    let Ok((engine, mut channel)) = spawned else {
        unreachable!("checked above")
    };
    let mut settled = [0; SETTLED.len()];
    let heard = channel.reader.read_exact(&mut settled);
    assert!(heard.is_ok(), "{heard:?}");
    (engine, channel)
}

fn event() -> OwnedHandle {
    let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
    assert!(!raw.is_null());
    unsafe { OwnedHandle::from_raw_handle(raw) }
}

#[test]
fn an_event_survives_the_trip_into_the_engine_and_back() {
    let (engine, _channel) = engine();
    let event = event();
    let back = give_to_engine(&engine, event.as_handle())
        .and_then(|value| take_from_engine(&engine, value));
    assert!(back.is_ok(), "{:?}", back.as_ref().err());
    let Ok(back) = back else { return };
    let signalled = || unsafe { WaitForSingleObject(event.as_raw_handle(), 0) };
    assert_eq!(signalled(), WAIT_TIMEOUT);
    assert_ne!(unsafe { SetEvent(back.as_raw_handle()) }, 0);
    assert_eq!(signalled(), WAIT_OBJECT_0);
}

#[test]
fn every_five_step_sequence_takes_each_given_handle_exactly_once() {
    const STEPS: u32 = 5;
    let (engine, _channel) = engine();
    let event = event();
    for sequence in 0..4u32.pow(STEPS) {
        let mut given: Vec<u64> = Vec::new();
        let mut spent: Vec<u64> = Vec::new();
        for step in 0..STEPS {
            match sequence / 4u32.pow(step) % 4 {
                0 => {
                    let value = give_to_engine(&engine, event.as_handle());
                    assert!(value.is_ok(), "{sequence}: {value:?}");
                    let value = value.unwrap_or_default();
                    assert!(!given.contains(&value), "{sequence}: given twice");
                    spent.retain(|old| *old != value);
                    given.push(value);
                }
                1 => {
                    if let Some(value) = given.pop() {
                        assert!(take_from_engine(&engine, value).is_ok(), "{sequence}");
                        spent.push(value);
                    }
                }
                2 => {
                    if let Some(value) = spent.last() {
                        assert!(
                            take_from_engine(&engine, *value).is_err(),
                            "{sequence}: the engine kept a copy after the shell took it"
                        );
                    }
                }
                _ => assert!(take_from_engine(&engine, u64::MAX).is_err()),
            }
        }
        for value in given {
            assert!(take_from_engine(&engine, value).is_ok(), "{sequence}");
        }
    }
}
