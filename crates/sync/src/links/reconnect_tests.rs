use std::collections::BTreeMap;

use mobile_sync::ChainStatus;
use mobile_sync::companion::{Companion, LoadInput};
use mobile_sync::host::Host;
use serde_json::{Value, json};
use state::sync_engine::{
    Clock, Listing, LogFile, Op, ScopeState, SyncRecord, TransportError, format_hlc,
    restore_journal,
};

use super::fresh_scope_after;

const DEVICE: &str = "local";
const KEY: &str = "bm:k";

struct Offline;

impl Host for Offline {
    fn chain_status(&self) -> ChainStatus {
        ChainStatus::Unavailable
    }

    fn read(&self, _: &str, _: &[String]) -> Result<Listing, TransportError> {
        unreachable!()
    }

    fn write(&self, _: &str, _: &str) -> Result<String, TransportError> {
        unreachable!()
    }

    fn remove(&self, _: &str, _: &[String]) -> Result<(), TransportError> {
        unreachable!()
    }

    fn persist_journal(&self, _: &str, _: &[String]) -> Result<(), TransportError> {
        unreachable!()
    }

    fn save_state(&self, _: &str, _: &BTreeMap<String, u64>) -> bool {
        true
    }
}

fn change_folder(scope: ScopeState) -> ScopeState {
    let mut phone = Companion::new();
    let input = LoadInput {
        device: DEVICE.into(),
        folder: Some("new".into()),
        state: Some(json!({"v": 1, "device": DEVICE, "scopes": {"p:x": scope.to_value()}})),
        ..LoadInput::default()
    };
    assert!(phone.load(input, &Offline, 1).unwrap().saved);
    phone.state().unwrap().scopes["p:x"].clone()
}

fn relink(scope: ScopeState) -> ScopeState {
    let fresh = fresh_scope_after(Some(scope), DEVICE);
    assert_eq!(fresh.await_remote, Some(true));
    assert_eq!(fresh.unapplied, [KEY]);
    assert!(fresh.base.is_empty());
    fresh
}

fn replay(scope: &mut ScopeState, log: &LogFile) {
    let mut clock = Clock::with_now(DEVICE, None, || 1);
    restore_journal(scope, std::slice::from_ref(log), &mut clock, 0);
}

fn walk(scope: &ScopeState, previous: &[SyncRecord], reconnect: fn(ScopeState) -> ScopeState) {
    let seq = scope.seq + 1;
    for counter in 0..3 {
        for value in [Value::from(seq), Value::Null] {
            let op = Op {
                k: KEY.into(),
                h: format_hlc(1, counter, DEVICE),
                v: value,
            };
            let mut writes = previous.to_vec();
            writes.push(SyncRecord {
                h: op.h.clone(),
                v: op.v.clone(),
                o: (DEVICE.into(), seq),
            });
            let expected = writes
                .iter()
                .max_by_key(|r| (&r.h, r.v.is_null(), r.o.1))
                .unwrap();
            let log = LogFile {
                v: 1,
                kind: "log".into(),
                device: DEVICE.into(),
                seq,
                at: 1,
                ops: vec![op.clone()],
            };
            for journaled in [false, true] {
                let mut next = scope.clone();
                if journaled {
                    replay(&mut next, &log);
                } else {
                    next.outbox.push(op.clone());
                }
                let saved = ScopeState::from_value(&next.to_value()).unwrap();
                let mut rebuilt = reconnect(saved);
                assert_eq!(
                    &rebuilt.records[KEY], expected,
                    "writes={writes:?}, journaled={journaled}"
                );
                assert_eq!(rebuilt.seq, next.seq);
                assert_eq!(rebuilt.journal, next.journal);
                assert_eq!(rebuilt.outbox, next.outbox);
                replay(&mut rebuilt, &log);
                assert_eq!(rebuilt.seq, seq);
                assert_eq!(&rebuilt.records[KEY], expected);
                if seq < 3 {
                    walk(&rebuilt, &writes, reconnect);
                }
            }
        }
    }
}

#[test]
fn relinking_keeps_the_winning_queued_write() {
    walk(&ScopeState::default(), &[], relink);
}

#[test]
fn changing_folders_keeps_the_winning_queued_write_and_base() {
    walk(&ScopeState::default(), &[], |scope| {
        let fresh = change_folder(scope);
        let value = &fresh.records[KEY].v;
        assert_eq!(
            fresh.base_value(KEY).as_ref(),
            (!value.is_null()).then_some(value)
        );
        fresh
    });
}
