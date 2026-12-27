#[cfg_attr(windows, path = "launch_guard/windows.rs")]
#[cfg_attr(not(windows), path = "launch_guard/unsupported.rs")]
mod adapter;

pub(crate) use adapter::note;
use ardia_state::DataDir;
use ardia_state::persistence::{Limits, PersistError};
use ardia_telemetry::{Client, still_valid};
use serde_json::{Map, Value, json};
use std::time::Duration;

const START_FAILURE: &str = "start-failure.json";

fn start_failure_props(record: &Value) -> Option<Map<String, Value>> {
    let kind = record["kind"]
        .as_str()
        .filter(|kind| ["library", "mismatch", "refused"].contains(kind))?;
    Some(Map::from_iter([
        ("kind".to_owned(), json!(kind)),
        ("code".to_owned(), json!(record["code"].as_i64()?)),
        (
            "blocked_by_policy".to_owned(),
            json!(record["blockedByPolicy"].as_bool()?),
        ),
    ]))
}

fn send_start_failure(client: &Client, dir: &DataDir) -> Result<bool, PersistError> {
    if !dir.exists(START_FAILURE) {
        return Ok(false);
    }
    let consent = crate::counted::token();
    let since_epoch = dir
        .path(START_FAILURE)?
        .metadata()?
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let failed_at = since_epoch.as_millis() as i64;
    let record = match dir.read_json(START_FAILURE, Limits::DOCUMENT) {
        Err(PersistError::Json(_)) => None,
        read => read?,
    };
    let removed = client
        .write_under_profile(|| dir.remove(START_FAILURE))
        .ok_or(PersistError::Fenced)??;
    let decided_before = client
        .saved_number("decidedAt")
        .is_some_and(|decided| decided < failed_at);
    let may_send = removed
        && still_valid(consent.as_ref())
        && decided_before
        && failed_at <= crate::telemetry_events::now_ms();
    let Some(props) = record.as_ref().and_then(start_failure_props) else {
        return Ok(false);
    };
    Ok(may_send
        && client.capture(
            "app_start_failed",
            &props,
            consent.as_ref(),
            Default::default(),
        ))
}

pub(crate) fn report_start_failure(client: &Client) {
    if adapter::RECORDS_FAILED_STARTS {
        look_for_a_start_failure(client);
    }
}

fn look_for_a_start_failure(client: &Client) {
    let dir = DataDir::new(client.data_dir());
    client.every(Duration::ZERO, None, move || {
        if let Some(client) = ardia_telemetry::client()
            && let Err(problem) = send_start_failure(&client, &dir)
        {
            log::warn!("couldn't report the last failed start: {problem}");
        }
    });
}

#[cfg(test)]
mod start_failure_tests {
    use super::*;
    use crate::telemetry::test_client::{Started, start_isolated};
    use ardia_telemetry::SharingSource;
    use std::time::SystemTime;

    const SETTLE: Duration = Duration::from_secs(60);
    const BLOCKED: &str =
        r#"{"kind":"library","code":4551,"blockedByPolicy":true,"path":"C:\\Users\\Ann"}"#;

    fn leave(started: &Started, record: &str, at: SystemTime) -> DataDir {
        let dir = DataDir::new(started.client.data_dir());
        dir.write_atomic(START_FAILURE, record.as_bytes()).unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(dir.path(START_FAILURE).unwrap());
        file.unwrap().set_modified(at).unwrap();
        dir
    }

    fn sent(started: &Started) -> Vec<Value> {
        assert!(started.client.persist_now(SETTLE));
        let local = started.client.data_dir().join("Telemetry").join("local");
        let (kept, _) = crate::report_local::collect(&local, 0);
        let lines = kept.split(|byte| *byte == b'\n');
        lines
            .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
            .filter(|line| line["event"] == "app_start_failed" && line["sent"] == true)
            .collect()
    }

    pub(super) fn left_and_sent_after_a_start(start: fn(&Client)) -> (bool, usize) {
        let started = start_isolated(true);
        let dir = leave(&started, BLOCKED, SystemTime::now());
        start(&started.client);
        let (done, finished) = std::sync::mpsc::channel();
        started.client.every(Duration::ZERO, None, move || {
            let _ = done.send(());
        });
        finished.recv_timeout(SETTLE).unwrap();
        (dir.exists(START_FAILURE), sent(&started).len())
    }

    #[test]
    fn the_look_at_start_sends_and_removes_the_record() {
        assert_eq!(
            left_and_sent_after_a_start(look_for_a_start_failure),
            (false, 1)
        );
    }

    #[test]
    fn a_failed_start_is_sent_once_with_only_its_kind_code_and_block() {
        let started = start_isolated(true);
        let dir = leave(&started, BLOCKED, SystemTime::now());
        assert!(send_start_failure(&started.client, &dir).unwrap());
        assert!(!dir.exists(START_FAILURE));
        assert!(!send_start_failure(&started.client, &dir).unwrap());
        let sent = sent(&started);
        assert_eq!(sent.len(), 1);
        let props = &sent[0]["properties"];
        assert_eq!(props["kind"], "library");
        assert_eq!(props["code"], 4551);
        assert_eq!(props["blocked_by_policy"], true);
        assert!(!sent[0].to_string().contains("Ann"));
    }

    #[test]
    fn a_record_that_may_not_be_sent_is_removed_unsent() {
        type Change = fn(&Started);
        let now = SystemTime::now();
        let keep: Change = |_| {};
        let mut cases: Vec<(bool, &str, SystemTime, Change)> = vec![
            (false, BLOCKED, now, keep),
            (true, BLOCKED, now + ardia_telemetry::HOUR, keep),
            (false, BLOCKED, now, |started| {
                started
                    .client
                    .set_sharing(true, SharingSource::Settings, None);
            }),
            (false, BLOCKED, now, |started| {
                started.client.start_watch("FB-1", 1);
            }),
            (true, BLOCKED, now, |started| {
                let undecided = Map::from_iter([("decidedAt".to_owned(), Value::Null)]);
                started.client.save_fields(undecided);
            }),
        ];
        cases.extend(
            [
                "",
                "[]",
                r#"{"kind":"C:\\Users\\Ann","code":1,"blockedByPolicy":false}"#,
                r#"{"kind":"library","code":"Ann","blockedByPolicy":false}"#,
                r#"{"kind":"library","code":1,"blockedByPolicy":"Ann"}"#,
            ]
            .map(|odd| (true, odd, now, keep)),
        );
        for (case, (sharing, record, at, change)) in cases.into_iter().enumerate() {
            let started = start_isolated(sharing);
            let dir = leave(&started, record, at);
            change(&started);
            assert!(
                !send_start_failure(&started.client, &dir).unwrap(),
                "{case}"
            );
            assert!(!dir.exists(START_FAILURE), "{case}");
            assert!(sent(&started).is_empty(), "{case}");
        }
    }

    #[test]
    fn a_record_that_cannot_be_removed_is_kept_and_not_sent() {
        let started = start_isolated(true);
        let dir = leave(&started, BLOCKED, SystemTime::now());
        let queued = started.client.dev_state().queued_events;
        assert!(started.client.seal_by(std::time::Instant::now() + SETTLE));
        assert!(send_start_failure(&started.client, &dir).is_err());
        assert!(dir.exists(START_FAILURE));
        assert_eq!(started.client.dev_state().queued_events, queued);
    }
}
