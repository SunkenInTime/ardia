use std::collections::BTreeSet;
use std::path::Path;

use serde_json::json;

use super::bridge_shim;
use super::crx;
use super::extensions::{self, Foreign};
use super::fake_engine::{config, write};
use super::staging;

fn vet(
    target: &Path,
    journaled: &BTreeSet<String>,
    foreign: &Foreign,
) -> impl Fn(&Path) -> Result<(), String> {
    let target = target.to_path_buf();
    let journaled = journaled.clone();
    let foreign = foreign.clone();
    move |next| extensions::vet(next, &target, false, &journaled, &foreign)
}

const KEY: &str =
    "-----BEGIN PUBLIC KEY-----\nc2FtcGxlLXB1YmxpYy1rZXktYnl0ZXM=\n-----END PUBLIC KEY-----";

#[test]
fn a_candidate_with_another_identity_never_replaces_the_active_tree() {
    let plugin = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let manifest = json!({ "manifest_version": 3, "name": "E", "version": "1" });
    write(
        &plugin.path().join("ext/manifest.json"),
        &manifest.to_string(),
    );
    write(&plugin.path().join("ext/c.js"), "1");
    let target = staging::staged_dir(data.path(), "p", "companion").unwrap();
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    let journaled = BTreeSet::from([crx::id_for_path(&target).unwrap()]);
    let none = Foreign::new();
    staging::stage_prepared(
        plugin.path(),
        "ext",
        &target,
        vet(&target, &journaled, &none),
    )
    .unwrap();
    let working = std::fs::read_to_string(target.join("manifest.json")).unwrap();

    let mut keyed = manifest;
    keyed["key"] = json!(KEY);
    write(&plugin.path().join("ext/manifest.json"), &keyed.to_string());
    write(&plugin.path().join("ext/c.js"), "2");
    let keyed_id = crx::id_from_manifest_key(&plugin.path().join("ext"))
        .unwrap()
        .unwrap();
    let foreign = Foreign::from([("Default".to_owned(), BTreeSet::from([keyed_id]))]);
    let unjournaled = BTreeSet::new();
    for (journaled, foreign, reason) in [
        (&journaled, &none, extensions::OTHER_ID),
        (&unjournaled, &foreign, extensions::ALREADY_HAD),
    ] {
        let refused = staging::stage_prepared(
            plugin.path(),
            "ext",
            &target,
            vet(&target, journaled, foreign),
        );
        assert_eq!(refused, Err(reason.to_owned()));
        assert_eq!(
            std::fs::read_to_string(target.join("manifest.json")).unwrap(),
            working
        );
        assert_eq!(std::fs::read_to_string(target.join("c.js")).unwrap(), "1");
        let parent = target.parent().unwrap();
        let names: Vec<String> = std::fs::read_dir(parent)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["companion".to_owned()], "nothing else is left");
    }
}

#[test]
fn an_invalid_or_foreign_crx_is_refused_before_it_replaces_the_package() {
    let plugin = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let raw = [3u8; 16];
    let good = crx::package(&raw, b"zip");
    std::fs::create_dir_all(plugin.path()).unwrap();
    std::fs::write(plugin.path().join("tool.crx"), &good).unwrap();
    let target = staging::staged_dir(data.path(), "p", "tool")
        .unwrap()
        .with_extension("crx");
    let journaled = BTreeSet::from([crx::encode_id(&raw)]);
    let none = Foreign::new();
    let vet = |next: &Path| extensions::vet(next, &target, true, &journaled, &none);
    staging::stage_prepared(plugin.path(), "tool.crx", &target, vet).unwrap();
    for broken in [b"not a package".to_vec(), crx::package(&[4u8; 16], b"zip")] {
        std::fs::write(plugin.path().join("tool.crx"), &broken).unwrap();
        assert!(staging::stage_prepared(plugin.path(), "tool.crx", &target, vet).is_err());
        assert_eq!(
            std::fs::read(&target).unwrap(),
            good,
            "the last package stays"
        );
    }
}

#[test]
fn dropping_the_manifest_key_is_caught_by_the_path_derived_id() {
    let plugin = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let keyed = json!({ "manifest_version": 3, "name": "E", "version": "1", "key": KEY });
    write(&plugin.path().join("ext/manifest.json"), &keyed.to_string());
    let keyed_id = crx::id_from_manifest_key(&plugin.path().join("ext"))
        .unwrap()
        .unwrap();
    let target = staging::staged_dir(data.path(), "p", "companion").unwrap();
    let journaled = BTreeSet::from([keyed_id.clone()]);
    let none = Foreign::new();
    let vet = |next: &Path| extensions::vet(next, &target, false, &journaled, &none);
    staging::stage_prepared(plugin.path(), "ext", &target, vet).unwrap();

    let unkeyed = json!({ "manifest_version": 3, "name": "E", "version": "2" });
    write(
        &plugin.path().join("ext/manifest.json"),
        &unkeyed.to_string(),
    );
    let derived = crx::id_for_path(&target).unwrap();
    assert_ne!(derived, keyed_id);
    let refused = staging::stage_prepared(plugin.path(), "ext", &target, vet);
    assert_eq!(refused, Err(extensions::OTHER_ID.to_owned()));
    let kept = std::fs::read_to_string(target.join("manifest.json")).unwrap();
    assert!(kept.contains("\"key\""), "the keyed tree stays");

    let real = std::fs::canonicalize(&target).unwrap();
    #[cfg(unix)]
    {
        use sha2::Digest as _;
        use std::os::unix::ffi::OsStrExt as _;
        let digest = sha2::Sha256::digest(real.as_os_str().as_bytes());
        assert_eq!(derived, crx::encode_id(&digest[..crx::ID_BYTES]));
        let linked = tempfile::tempdir().unwrap();
        let alias = linked.path().join("alias");
        std::os::unix::fs::symlink(target.parent().unwrap(), &alias).unwrap();
        assert_eq!(
            crx::id_for_path(&alias.join("companion")).unwrap(),
            derived,
            "Chromium resolves links before it derives the id"
        );
    }
    assert!(real.is_absolute());
}

#[test]
fn a_restage_that_fails_keeps_the_last_working_tree() {
    let plugin = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let good = r#"{"manifest_version":3,"name":"X","version":"1","content_scripts":[{"matches":["https://example.com/*"],"js":["c.js"]}]}"#;
    write(&plugin.path().join("ext/manifest.json"), good);
    write(&plugin.path().join("ext/c.js"), "1");
    let target = staging::staged_dir(data.path(), "p", "companion").unwrap();
    let inject = |next: &Path| bridge_shim::inject(next, &config(), "companion");
    staging::stage_prepared(plugin.path(), "ext", &target, inject).expect("the first stage works");
    let working = std::fs::read_to_string(target.join("manifest.json")).unwrap();
    assert!(target.join(bridge_shim::BACKGROUND_FILE).is_file());

    for broken in [
        "{ not json".to_owned(),
        r#"{"manifest_version":3,"web_accessible_resources":[{"resources":["%61rdia_bridge/*"],"matches":["<all_urls>"]}]}"#.to_owned(),
        r#"{"manifest_version":2}"#.to_owned(),
    ] {
        write(&plugin.path().join("ext/manifest.json"), &broken);
        write(&plugin.path().join("ext/c.js"), "2");
        assert!(staging::stage_prepared(plugin.path(), "ext", &target, inject).is_err());
        assert_eq!(
            std::fs::read_to_string(target.join("manifest.json")).unwrap(),
            working,
            "the previous tree stays in place"
        );
        assert_eq!(std::fs::read_to_string(target.join("c.js")).unwrap(), "1");
        assert!(target.join(bridge_shim::BACKGROUND_FILE).is_file());
        let parent = target.parent().unwrap();
        let leftovers: Vec<String> = std::fs::read_dir(parent)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "companion")
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
    }

    write(&plugin.path().join("ext/manifest.json"), good);
    staging::stage_prepared(plugin.path(), "ext", &target, inject).unwrap();
    assert_eq!(std::fs::read_to_string(target.join("c.js")).unwrap(), "2");
}

#[test]
fn swap_in_restores_the_previous_folder_when_replacing_fails() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("live");
    write(&target.join("manifest.json"), "working");
    let missing = dir.path().join("does-not-exist");
    assert!(staging::swap_in(&missing, &target).is_err());
    assert_eq!(
        std::fs::read_to_string(target.join("manifest.json")).unwrap(),
        "working"
    );
    assert!(!dir.path().join("live.prev").exists());
}

#[test]
fn an_older_journal_with_landed_crx_still_proves_ownership() {
    let data = tempfile::tempdir().unwrap();
    let id = "a".repeat(32);
    let journal_path = staging::root(data.path()).join(staging::JOURNAL_FILE);
    write(
        &journal_path,
        &serde_json::json!({
            "version": 1,
            "owned": [],
            "pending": [{
                "plugin": "p",
                "name": "tool",
                "profile": "Default",
                "expectedId": id,
                "path": "/tmp/tool.crx",
                "crx": true,
                "discard": false,
                "landed": true,
                "sinceMs": shell::diagnostics::now_ms()
            }]
        })
        .to_string(),
    );
    let loaded = super::journal::Journal::load(data.path());
    assert_eq!(loaded.pending().len(), 1);
    assert!(loaded.pending()[0].landed);
    let engine = super::fake_engine::FakeEngine::with_profiles(&["Default"]);
    engine.installed.lock().insert(
        "Default".into(),
        vec![(
            id.clone(),
            format!("/Users/me/Library/Application Support/Ardia/Default/Extensions/{id}/1.0_0"),
        )],
    );
    let journal = parking_lot::Mutex::new(loaded);
    let suspensions = parking_lot::Mutex::new(super::suspension::Suspensions::in_memory());
    let problems = super::suspension::suspend(engine.as_ref(), &journal, &suspensions);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(suspensions.lock().held().len(), 1);
    super::extensions::remove_all(engine.as_ref(), &journal, data.path(), "p");
    assert!(engine.ids("Default").is_empty());
    assert!(journal.lock().pending().is_empty());
}

#[test]
fn a_late_install_reply_after_timeout_marks_the_pending_record_landed() {
    struct DelayedEnv {
        callback: parking_lot::Mutex<Option<super::env::Done>>,
    }
    impl super::env::V3Env for DelayedEnv {
        fn state(&self) -> Option<std::sync::Arc<state::BrowserState>> {
            None
        }
        fn watch(&self, _changed: super::env::Watcher) -> Option<super::env::Guard> {
            None
        }
        fn dispatch(&self, _action: state::Action) -> Result<Option<state::TabId>, String> {
            Ok(None)
        }
        fn control(&self, _method: &str, _params: serde_json::Value, done: super::env::Done) {
            done(Ok(serde_json::Value::Null));
        }
        fn devtools(&self, _op: super::env::DevtoolsOp, done: super::env::Done) {
            done(Ok(serde_json::Value::Null));
        }
        fn changed(&self) {}
        fn toast(&self, _title: &str, _message: &str) {}
        fn engine_call(
            &self,
            _profile: &str,
            _service: &str,
            _args: serde_json::Value,
            done: super::env::Done,
        ) {
            *self.callback.lock() = Some(done);
        }
    }
    let env = std::sync::Arc::new(DelayedEnv {
        callback: parking_lot::Mutex::new(None),
    });
    let journal =
        std::sync::Arc::new(parking_lot::Mutex::new(super::journal::Journal::in_memory()));
    let id = "b".repeat(32);
    let slot = super::journal::Pending {
        plugin: "p".into(),
        name: "tool".into(),
        profile: "Default".into(),
        expected_id: Some(id.clone()),
        path: "/tmp/tool.crx".into(),
        crx: true,
        discard: false,
        landed: false,
        since_ms: super::extensions_round::now_ms(),
    };
    journal.lock().begin(slot.clone()).unwrap();
    let host = super::lane::EnvHost {
        env: env.clone(),
        journal: std::sync::Arc::clone(&journal),
    };
    let timed_out = host.call_pending_within(
        "Default",
        super::extensions::INSTALL_CRX,
        serde_json::json!({ "path": "/tmp/tool.crx" }),
        &slot,
        &BTreeSet::new(),
        std::time::Duration::from_millis(10),
    );
    assert_eq!(timed_out, Err(super::lane::TIMED_OUT.to_owned()));
    assert!(!journal.lock().pending()[0].landed);
    let done = env.callback.lock().take().unwrap();
    done(Ok(serde_json::json!({ "id": id })));
    let pending = journal.lock().pending().to_vec();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].landed);
    assert_eq!(pending[0].expected_id.as_deref(), Some(id.as_str()));
}

struct StubEnv {
    callbacks: parking_lot::Mutex<Vec<super::env::Done>>,
    drop_immediately: bool,
}

impl super::env::V3Env for StubEnv {
    fn state(&self) -> Option<std::sync::Arc<state::BrowserState>> {
        None
    }
    fn watch(&self, _changed: super::env::Watcher) -> Option<super::env::Guard> {
        None
    }
    fn dispatch(&self, _action: state::Action) -> Result<Option<state::TabId>, String> {
        Ok(None)
    }
    fn control(&self, _method: &str, _params: serde_json::Value, done: super::env::Done) {
        done(Ok(serde_json::Value::Null));
    }
    fn devtools(&self, _op: super::env::DevtoolsOp, done: super::env::Done) {
        done(Ok(serde_json::Value::Null));
    }
    fn changed(&self) {}
    fn toast(&self, _title: &str, _message: &str) {}
    fn engine_call(
        &self,
        _profile: &str,
        _service: &str,
        _args: serde_json::Value,
        done: super::env::Done,
    ) {
        if !self.drop_immediately {
            self.callbacks.lock().push(done);
        }
    }
}

#[test]
fn a_dropped_pending_install_returns_dropped_immediately() {
    let env = std::sync::Arc::new(StubEnv {
        callbacks: parking_lot::Mutex::new(Vec::new()),
        drop_immediately: true,
    });
    let journal =
        std::sync::Arc::new(parking_lot::Mutex::new(super::journal::Journal::in_memory()));
    let slot = super::journal::Pending {
        plugin: "p".into(),
        name: "tool".into(),
        profile: "Default".into(),
        expected_id: Some("c".repeat(32)),
        path: "/tmp/tool.crx".into(),
        crx: true,
        discard: false,
        landed: false,
        since_ms: super::extensions_round::now_ms(),
    };
    journal.lock().begin(slot.clone()).unwrap();
    let host = super::lane::EnvHost { env, journal };
    let start = std::time::Instant::now();
    let result = host.call_pending_within(
        "Default",
        super::extensions::INSTALL_CRX,
        serde_json::json!({ "path": "/tmp/tool.crx" }),
        &slot,
        &BTreeSet::new(),
        std::time::Duration::from_secs(10),
    );
    assert_eq!(result, Err(super::lane::DROPPED.to_owned()));
    assert!(start.elapsed() < std::time::Duration::from_secs(2));
}

#[test]
fn a_late_mismatched_crx_queues_discard_instead_of_adopting() {
    let env = std::sync::Arc::new(StubEnv {
        callbacks: parking_lot::Mutex::new(Vec::new()),
        drop_immediately: false,
    });
    let journal =
        std::sync::Arc::new(parking_lot::Mutex::new(super::journal::Journal::in_memory()));
    let expected = "d".repeat(32);
    let mismatched = "e".repeat(32);
    let slot = super::journal::Pending {
        plugin: "p".into(),
        name: "tool".into(),
        profile: "Default".into(),
        expected_id: Some(expected),
        path: "/tmp/tool.crx".into(),
        crx: true,
        discard: false,
        landed: false,
        since_ms: super::extensions_round::now_ms(),
    };
    journal.lock().begin(slot.clone()).unwrap();
    let host = super::lane::EnvHost {
        env: env.clone(),
        journal: std::sync::Arc::clone(&journal),
    };
    let timed_out = host.call_pending_within(
        "Default",
        super::extensions::INSTALL_CRX,
        serde_json::json!({ "path": "/tmp/tool.crx" }),
        &slot,
        &BTreeSet::new(),
        std::time::Duration::from_millis(5),
    );
    assert_eq!(timed_out, Err(super::lane::TIMED_OUT.to_owned()));
    let done = env.callbacks.lock().remove(0);
    done(Ok(serde_json::json!({ "id": mismatched })));
    let pending = journal.lock().pending().to_vec();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].discard);
    assert!(pending[0].landed);
    assert_eq!(pending[0].expected_id.as_deref(), Some(mismatched.as_str()));
}

#[test]
fn an_older_timed_out_reply_cannot_erase_a_newer_retry_record() {
    let env = std::sync::Arc::new(StubEnv {
        callbacks: parking_lot::Mutex::new(Vec::new()),
        drop_immediately: false,
    });
    let journal =
        std::sync::Arc::new(parking_lot::Mutex::new(super::journal::Journal::in_memory()));
    let id = "f".repeat(32);
    let slot = super::journal::Pending {
        plugin: "p".into(),
        name: "tool".into(),
        profile: "Default".into(),
        expected_id: Some(id.clone()),
        path: "/tmp/tool.crx".into(),
        crx: true,
        discard: false,
        landed: false,
        since_ms: super::extensions_round::now_ms(),
    };
    let host = super::lane::EnvHost {
        env: env.clone(),
        journal: std::sync::Arc::clone(&journal),
    };
    journal.lock().begin(slot.clone()).unwrap();
    assert_eq!(
        host.call_pending_within(
            "Default",
            super::extensions::INSTALL_CRX,
            serde_json::json!({ "path": "/tmp/tool.crx" }),
            &slot,
            &BTreeSet::new(),
            std::time::Duration::from_millis(5),
        ),
        Err(super::lane::TIMED_OUT.to_owned())
    );
    journal.lock().begin(slot.clone()).unwrap();
    assert_eq!(
        host.call_pending_within(
            "Default",
            super::extensions::INSTALL_CRX,
            serde_json::json!({ "path": "/tmp/tool.crx" }),
            &slot,
            &BTreeSet::new(),
            std::time::Duration::from_millis(5),
        ),
        Err(super::lane::TIMED_OUT.to_owned())
    );
    let mut callbacks = env.callbacks.lock();
    let older = callbacks.remove(0);
    let newer = callbacks.remove(0);
    drop(callbacks);
    newer(Ok(serde_json::json!({ "id": id })));
    older(Ok(serde_json::json!({ "canceled": true })));
    let pending = journal.lock().pending().to_vec();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].landed);
    assert_eq!(pending[0].expected_id.as_deref(), Some(id.as_str()));
}

#[test]
fn an_older_crx_that_lands_after_a_new_package_queues_discard_without_replacing_the_new_request() {
    let mut journal = super::journal::Journal::in_memory();
    let old_id = "a".repeat(32);
    let new_id = "b".repeat(32);
    let now = super::extensions_round::now_ms();
    let older = super::journal::Pending {
        plugin: "p".into(),
        name: "tool".into(),
        profile: "Default".into(),
        expected_id: Some(old_id.clone()),
        path: "/tmp/tool.crx".into(),
        crx: true,
        discard: false,
        landed: false,
        since_ms: now,
    };
    journal.begin(older.clone()).unwrap();
    let older_tag = journal.slot_tag(&older);
    let newer = super::journal::Pending {
        expected_id: Some(new_id.clone()),
        ..older.clone()
    };
    journal.begin(newer).unwrap();
    let newer_tag = journal.slot_tag(&older);
    journal
        .land_late(&older, older_tag, &old_id, false, now)
        .unwrap();
    assert_eq!(journal.slot_tag(&older), newer_tag);
    let pending = journal.pending();
    assert_eq!(pending.len(), 2);
    assert!(
        pending
            .iter()
            .any(|p| !p.discard && !p.landed && p.expected_id.as_deref() == Some(new_id.as_str()))
    );
    assert!(
        pending
            .iter()
            .any(|p| p.discard && p.landed && p.expected_id.as_deref() == Some(old_id.as_str()))
    );
}

#[test]
fn a_late_mismatched_crx_that_preexisted_never_queues_discard() {
    let mut journal = super::journal::Journal::in_memory();
    let expected = "a".repeat(32);
    let user_ext = "c".repeat(32);
    let now = super::extensions_round::now_ms();
    let slot = super::journal::Pending {
        plugin: "p".into(),
        name: "tool".into(),
        profile: "Default".into(),
        expected_id: Some(expected),
        path: "/tmp/tool.crx".into(),
        crx: true,
        discard: false,
        landed: false,
        since_ms: now,
    };
    journal.begin(slot.clone()).unwrap();
    let tag = journal.slot_tag(&slot);
    journal.land_late(&slot, tag, &user_ext, true, now).unwrap();
    assert!(journal.pending().is_empty());
}
