use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::client::{CaptureOptions, Client, ClientSession, PreviousSession};
use crate::consent::Consent;
use crate::{LaunchProbe, scope};

type Job = Box<dyn FnOnce() + Send>;

pub(crate) fn on_a_thread(job: Job) -> std::io::Result<()> {
    let scope = scope::Carried::here();
    std::thread::Builder::new()
        .name("ardia-telemetry-launch".into())
        .spawn(ardia_platform::scheduling::background(move || {
            scope.run(job)
        }))
        .map(|_| ())
}

pub(crate) fn events_later(
    client: &Arc<Client>,
    session: &ClientSession,
    props: Map<String, Value>,
    probe: LaunchProbe,
    consent: Option<Consent>,
    start: impl FnOnce(Job) -> std::io::Result<()>,
) {
    let (later, later_session) = (client.clone(), session.clone());
    let (later_props, later_consent) = (props.clone(), consent.clone());
    let started = start(Box::new(move || {
        let mut props = later_props;
        props.extend(probe());
        events(&later, &later_session, props, later_consent.as_ref());
    }));
    if started.is_err() {
        events(client, session, props, consent.as_ref());
    }
}

pub(crate) fn events(
    client: &Client,
    session: &ClientSession,
    extra: Map<String, Value>,
    consent: Option<&Consent>,
) {
    let mut props = Map::new();
    props.insert("previous_session".into(), json!(session.previous.as_str()));
    for (key, value) in extra {
        props.insert(key, value);
    }
    let info = client.info();
    if let Some(boot) = info.boot_time
        && session.previous == PreviousSession::Unclean
    {
        props.insert(
            "rebooted_since".into(),
            json!(session.last_launch_at.map(|last| boot > last)),
        );
    }
    client.capture("app_launched", &props, consent, CaptureOptions::default());
    if let Some(from) = &session.updated_from {
        let props = Map::from_iter([("from_version".to_owned(), json!(from))]);
        client.capture("app_updated", &props, consent, CaptureOptions::default());
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    #[test]
    fn without_a_thread_the_launch_is_told_at_once_and_never_waits_for_the_probe() {
        let _scope = scope::isolated();
        let dir = tempfile::tempdir().unwrap();
        let (client, session) = crate::client::start(crate::Config {
            data_dir: dir.path().to_path_buf(),
            info: crate::AppInfo {
                isolated: true,
                ..crate::AppInfo::default()
            },
            url: None,
            poster: None,
            continuing: false,
            launch_props: Map::new(),
        });
        let probed = Arc::new(AtomicUsize::new(0));
        let probe = |probed: &Arc<AtomicUsize>| -> LaunchProbe {
            let probed = Arc::clone(probed);
            Box::new(move || {
                probed.fetch_add(1, Ordering::SeqCst);
                Map::from_iter([("chip".to_owned(), json!("M9"))])
            })
        };
        let known = Map::from_iter([("memory_gb".to_owned(), json!(16))]);
        let mut held = None;
        events_later(
            &client,
            &session,
            known.clone(),
            probe(&probed),
            None,
            |job| {
                held = Some(job);
                Ok(())
            },
        );
        assert_eq!(launches(&client, dir.path()), Vec::<Value>::new());
        held.take().unwrap()();
        assert_eq!(probed.load(Ordering::SeqCst), 1);
        events_later(&client, &session, known, probe(&probed), None, |_| {
            Err(std::io::Error::other("no thread"))
        });
        assert_eq!(probed.load(Ordering::SeqCst), 1, "the probe can wait");
        let told = launches(&client, dir.path());
        crate::client::stop();
        assert_eq!(told.len(), 2, "each launch is told once: {told:?}");
        assert!(
            told.iter()
                .all(|told| told.to_string().contains("memory_gb"))
        );
        assert!(told[0].to_string().contains("M9"));
        assert!(!told[1].to_string().contains("M9"));
    }

    fn launches(client: &Client, dir: &std::path::Path) -> Vec<Value> {
        client.persist_now(Duration::from_secs(30));
        let Ok(files) = std::fs::read_dir(dir.join("Telemetry/local")) else {
            return Vec::new();
        };
        files
            .flatten()
            .flat_map(|file| {
                let text = std::fs::read_to_string(file.path()).unwrap_or_default();
                text.lines().map(str::to_owned).collect::<Vec<_>>()
            })
            .filter(|line| line.contains("\"event\":\"app_launched\""))
            .map(|line| serde_json::from_str(&line).unwrap())
            .collect()
    }
}
