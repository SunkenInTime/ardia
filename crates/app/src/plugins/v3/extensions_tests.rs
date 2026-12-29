use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::{Value, json};

use super::crx;
use super::extensions::{self, Foreign, Wanted};
use super::extensions_round::{FORMAT_CHANGED, in_crx_store, path_text};
use super::fake_engine::{FakeEngine, NO_LIST, fake_id, owned, wanted_at, write};
use super::staging::{self, Journal, Owned};

const KEY: &str =
    "-----BEGIN PUBLIC KEY-----\nc2FtcGxlLXB1YmxpYy1rZXktYnl0ZXM=\n-----END PUBLIC KEY-----";

fn unpacked(data: &Path, manifest: &str) -> Wanted {
    let target = staging::staged_dir(data, "p", "companion").unwrap();
    write(&target.join("manifest.json"), manifest);
    Wanted {
        name: "companion".into(),
        digest: "new".into(),
        path: target,
        crx: false,
    }
}

#[test]
fn an_extension_that_failed_to_restage_stays_installed() {
    let data = tempfile::tempdir().unwrap();
    let engine = FakeEngine::with_profiles(&["Default"]);
    let id = fake_id("working copy");
    let staged = staging::staged_dir(data.path(), "p", "companion").unwrap();
    engine.installed.lock().insert(
        "Default".into(),
        vec![(id.clone(), staged.display().to_string())],
    );
    let journal = Mutex::new(Journal::in_memory());
    journal
        .lock()
        .record(owned("p", "companion", "Default", &id))
        .unwrap();
    let keep: BTreeSet<String> = ["companion".to_owned()].into();
    let kept = extensions::sync(engine.as_ref(), &journal, data.path(), "p", &[], &keep);
    assert!(kept.removed.is_empty());
    assert_eq!(engine.ids("Default"), vec![id]);
    let gone = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        &[],
        &BTreeSet::new(),
    );
    assert_eq!(
        gone.removed.len(),
        1,
        "a name dropped from the manifest goes"
    );
    assert!(engine.ids("Default").is_empty());
}

#[test]
fn an_unpacked_refresh_whose_manifest_key_names_another_id_never_reloads() {
    let data = tempfile::tempdir().unwrap();
    let wanted = unpacked(
        data.path(),
        r#"{"manifest_version":3,"name":"E","version":"1","key":"AAAA"}"#,
    );
    let ours = fake_id("ours");
    let engine = FakeEngine::with_profiles(&["Default"]);
    engine.installed.lock().insert(
        "Default".into(),
        vec![(ours.clone(), wanted.path.display().to_string())],
    );
    let journal = Mutex::new(Journal::in_memory());
    journal
        .lock()
        .record(owned("p", "companion", "Default", &ours))
        .unwrap();
    let done = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        std::slice::from_ref(&wanted),
        &BTreeSet::new(),
    );
    assert_eq!(engine.calls_to(extensions::RELOAD), 0);
    assert!(
        done.problems
            .iter()
            .any(|problem| problem.contains(extensions::OTHER_ID)),
        "{:?}",
        done.problems
    );
    assert_eq!(journal.lock().of("p")[0].digest, "old");
}

#[test]
fn an_unpacked_id_the_user_took_over_is_never_reloaded_or_uninstalled() {
    let data = tempfile::tempdir().unwrap();
    let wanted = unpacked(
        data.path(),
        r#"{"manifest_version":3,"name":"E","version":"1"}"#,
    );
    let id = fake_id("shared id");
    let engine = FakeEngine::with_profiles(&["Default"]);
    engine
        .installed
        .lock()
        .insert("Default".into(), vec![(id.clone(), "/Users/me/ext".into())]);
    let journal = Mutex::new(Journal::in_memory());
    journal
        .lock()
        .record(owned("p", "companion", "Default", &id))
        .unwrap();
    let done = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        std::slice::from_ref(&wanted),
        &BTreeSet::new(),
    );
    assert_eq!(
        engine.calls_to(extensions::RELOAD),
        0,
        "the user's extension isn't reloaded"
    );
    assert!(
        done.problems
            .iter()
            .any(|problem| problem.contains(extensions::ALREADY_HAD))
    );
    assert!(journal.lock().of("p").is_empty(), "the claim is dropped");

    journal
        .lock()
        .record(owned("p", "companion", "Default", &id))
        .unwrap();
    let removed = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        &[],
        &BTreeSet::new(),
    );
    assert_eq!(
        engine.calls_to(extensions::UNINSTALL),
        0,
        "the user's extension isn't removed"
    );
    assert!(removed.removed.is_empty());
    assert_eq!(engine.ids("Default"), vec![id]);
    assert!(journal.lock().of("p").is_empty());

    let crx_store = format!("/Users/me/Profile/Extensions/{}/1.0_0", fake_id("crx"));
    assert!(in_crx_store(&crx_store, &fake_id("crx")));
}

#[test]
fn user_unpacked_copy_replacing_recorded_crx_is_never_uninstalled() {
    for (location, path) in [
        ("", "/Users/alice/my-unpacked-ext"),
        ("UNPACKED", ""),
        ("UNPACKED", "/Users/alice/my-unpacked-ext"),
    ] {
        let plugin = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        write(
            &plugin.path().join("ext/manifest.json"),
            br#"{"manifest_version":3,"name":"E","version":"2"}"#,
        );
        let target = staging::staged_dir(data.path(), "p", "companion").unwrap();
        staging::stage_prepared(plugin.path(), "ext", &target, |_| Ok(())).unwrap();
        let id = crx::unpacked_id(&target, &target).unwrap();
        let engine = FakeEngine::with_profiles(&["A"]);
        engine
            .installed
            .lock()
            .insert("A".into(), vec![(id.clone(), path.into())]);
        *engine.location.lock() = location.into();
        let host = engine.as_ref();
        let journal = Mutex::new(Journal::in_memory());
        let record_crx = || {
            journal
                .lock()
                .record(Owned {
                    crx: true,
                    ..owned("p", "companion", "A", &id)
                })
                .unwrap();
        };

        record_crx();
        let synced = extensions::sync(
            host,
            &journal,
            data.path(),
            "p",
            &[wanted_at("companion", &target, false)],
            &BTreeSet::new(),
        );
        assert!(
            synced
                .problems
                .iter()
                .any(|problem| problem.contains(extensions::ALREADY_HAD)),
            "{synced:?}"
        );
        assert!(journal.lock().of("p").is_empty());
        assert_eq!(engine.ids("A"), vec![id.clone()]);

        record_crx();
        let removed = extensions::remove_all(host, &journal, data.path(), "p");
        assert!(removed.problems.is_empty(), "{removed:?}");
        assert!(journal.lock().of("p").is_empty());
        assert_eq!(engine.ids("A"), vec![id.clone()]);
        assert!(
            !engine
                .calls
                .lock()
                .iter()
                .any(|(_, svc)| svc == extensions::UNINSTALL),
            "user copy must never be uninstalled ({location:?}, {path:?})"
        );
    }
}

#[test]
fn a_packed_replacement_without_a_path_is_never_reloaded_or_uninstalled() {
    let data = tempfile::tempdir().unwrap();
    let target = staging::staged_dir(data.path(), "p", "companion").unwrap();
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(
        target.join("manifest.json"),
        r#"{"manifest_version":3,"name":"E","version":"1"}"#,
    )
    .unwrap();
    let wanted = Wanted {
        name: "companion".into(),
        digest: "new".into(),
        path: target,
        crx: false,
    };
    let id = fake_id("now packed");
    let engine = FakeEngine::with_profiles(&["Default"]);
    engine
        .installed
        .lock()
        .insert("Default".into(), vec![(id.clone(), String::new())]);
    let journal = Mutex::new(Journal::in_memory());
    let claim = || {
        journal
            .lock()
            .record(owned("p", "companion", "Default", &id))
            .unwrap()
    };
    claim();
    let keep = BTreeSet::new();
    let refreshed = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        std::slice::from_ref(&wanted),
        &keep,
    );
    assert_eq!(engine.calls_to(extensions::RELOAD), 0);
    assert!(
        refreshed
            .problems
            .iter()
            .any(|problem| problem.contains(extensions::ALREADY_HAD))
    );
    assert!(journal.lock().of("p").is_empty(), "the claim is dropped");

    claim();
    let dropped = extensions::sync(engine.as_ref(), &journal, data.path(), "p", &[], &keep);
    assert!(dropped.removed.is_empty());
    claim();
    extensions::remove_all(engine.as_ref(), &journal, data.path(), "p");
    assert_eq!(engine.calls_to(extensions::UNINSTALL), 0);
    assert_eq!(engine.ids("Default"), vec![id]);
    assert!(journal.lock().of("p").is_empty());
}

#[test]
fn cleanup_that_cannot_list_keeps_the_record_and_never_uninstalls_blind() {
    let data = tempfile::tempdir().unwrap();
    let engine = FakeEngine::with_profiles(&["Default"]);
    let id = fake_id("listed later");
    let staged = staging::staged_dir(data.path(), "p", "companion").unwrap();
    engine.installed.lock().insert(
        "Default".into(),
        vec![(id.clone(), staged.display().to_string())],
    );
    let journal = Mutex::new(Journal::in_memory());
    journal
        .lock()
        .record(owned("p", "companion", "Default", &id))
        .unwrap();
    engine.refuse(extensions::LIST, NO_LIST);
    let blind = extensions::remove_all(engine.as_ref(), &journal, data.path(), "p");
    assert_eq!(engine.calls_to(extensions::UNINSTALL), 0);
    assert!(
        blind
            .problems
            .iter()
            .any(|problem| problem.contains(extensions::UNLISTED)),
        "{:?}",
        blind.problems
    );
    assert_eq!(
        journal.lock().of("p").len(),
        1,
        "the record waits for a list"
    );

    engine.allow(extensions::LIST);
    let listed = extensions::remove_all(engine.as_ref(), &journal, data.path(), "p");
    assert!(listed.problems.is_empty(), "{:?}", listed.problems);
    assert_eq!(listed.removed.len(), 1);
    assert!(engine.ids("Default").is_empty());
    assert!(!journal.lock().holds("p"));
}

#[test]
fn a_user_copy_in_one_profile_never_blocks_a_clean_profile() {
    let plugin = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let keyed = json!({ "manifest_version": 3, "name": "E", "version": "1", "key": KEY });
    write(&plugin.path().join("ext/manifest.json"), &keyed.to_string());
    let id = crx::id_from_manifest_key(&plugin.path().join("ext"))
        .unwrap()
        .unwrap();
    let user_path = path_text(elsewhere.path());
    let engine = FakeEngine::with_profiles(&["A", "B"]);
    engine
        .installed
        .lock()
        .insert("A".into(), vec![(id.clone(), user_path.clone())]);
    let journal = Mutex::new(Journal::in_memory());
    let root = staging::plugin_dir(data.path(), "p").unwrap();
    let foreign = extensions::foreign_ids(engine.as_ref(), &journal, &root);
    assert_eq!(foreign["A"], BTreeSet::from([id.clone()]));
    assert!(foreign["B"].is_empty());
    let target = staging::staged_dir(data.path(), "p", "companion").unwrap();
    let journaled = BTreeSet::new();
    let vet = |next: &Path| extensions::vet(next, &target, false, &journaled, &foreign);
    staging::stage_prepared(plugin.path(), "ext", &target, vet).expect("B is clean");
    let wanted = vec![Wanted {
        name: "companion".into(),
        digest: staging::digest(&target),
        path: target.clone(),
        crx: false,
    }];
    let synced = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        &wanted,
        &BTreeSet::new(),
    );
    assert_eq!(synced.installed.len(), 1, "{:?}", synced.problems);
    assert_eq!(synced.installed[0].profile, "B");
    assert!(
        synced
            .problems
            .iter()
            .any(|problem| problem.contains(extensions::ALREADY_HAD))
    );
    assert_eq!(
        engine.installed.lock()["A"],
        vec![(id.clone(), user_path)],
        "A's own copy is untouched"
    );
    assert_eq!(engine.ids("B"), vec![id.clone()]);
    assert!(journal.lock().owns("B", &id) && !journal.lock().owns("A", &id));

    let everywhere = Foreign::from([
        ("A".to_owned(), BTreeSet::from([id.clone()])),
        ("B".to_owned(), BTreeSet::from([id])),
    ]);
    let next = target.clone();
    assert_eq!(
        extensions::vet(&next, &target, false, &BTreeSet::new(), &everywhere),
        Err(extensions::ALREADY_HAD.to_owned())
    );
}

fn loaded_everywhere(data: &Path, profiles: &[&str]) -> (Arc<FakeEngine>, Mutex<Journal>, Wanted) {
    let plugin = tempfile::tempdir().unwrap();
    write(
        &plugin.path().join("ext/manifest.json"),
        r#"{"manifest_version":3,"name":"E","version":"2"}"#,
    );
    let target = staging::staged_dir(data, "p", "companion").unwrap();
    staging::stage_prepared(plugin.path(), "ext", &target, |_| Ok(())).unwrap();
    let id = crx::unpacked_id(&target, &target).unwrap();
    let engine = FakeEngine::with_profiles(profiles);
    let journal = Mutex::new(Journal::in_memory());
    for profile in profiles {
        engine.load(profile, &id, &path_text(&target));
        journal
            .lock()
            .record(owned("p", "companion", profile, &id))
            .unwrap();
    }
    (engine, journal, wanted_at("companion", &target, false))
}

fn digests(journal: &Mutex<Journal>) -> Vec<(String, String)> {
    let mut digests: Vec<(String, String)> = journal
        .lock()
        .of("p")
        .into_iter()
        .map(|owned| (owned.profile, owned.digest))
        .collect();
    digests.sort();
    digests
}

#[test]
fn a_refused_reload_is_reported_for_its_profile_alone_and_retried_next_sync() {
    let data = tempfile::tempdir().unwrap();
    let (engine, journal, wanted) = loaded_everywhere(data.path(), &["A", "B"]);
    engine.on_call(|_, profile, service, _| {
        (profile == "B" && service == extensions::RELOAD)
            .then(|| Err("the manifest didn't load".to_owned()))
    });
    let keep = BTreeSet::new();
    let want = std::slice::from_ref(&wanted);
    let first = extensions::sync(engine.as_ref(), &journal, data.path(), "p", want, &keep);
    let reloaded: Vec<&str> = first.reloaded.iter().map(|o| o.profile.as_str()).collect();
    assert_eq!(reloaded, vec!["A"]);
    assert_eq!(
        first.problems,
        vec!["companion in B: the manifest didn't load".to_owned()]
    );
    let new = wanted.digest.clone();
    assert_eq!(
        digests(&journal),
        vec![("A".into(), new.clone()), ("B".into(), "old".into())],
        "only the profile that reloaded records the update"
    );
    assert_eq!(engine.total(), 2, "nothing is uninstalled or rolled back");

    *engine.hook.lock() = None;
    let second = extensions::sync(engine.as_ref(), &journal, data.path(), "p", want, &keep);
    assert!(second.problems.is_empty(), "{:?}", second.problems);
    let reloaded: Vec<&str> = second.reloaded.iter().map(|o| o.profile.as_str()).collect();
    assert_eq!(reloaded, vec!["B"], "A is already current");
    assert_eq!(
        digests(&journal),
        vec![("A".into(), new.clone()), ("B".into(), new)]
    );
}

#[test]
fn a_reload_names_the_staged_folder_and_fails_once_the_id_loads_elsewhere() {
    let data = tempfile::tempdir().unwrap();
    let (engine, journal, wanted) = loaded_everywhere(data.path(), &["B"]);
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = Arc::clone(&asked);
    engine.on_call(move |engine, _, service, args| {
        if service == extensions::RELOAD {
            seen.lock().push(args.clone());
            for loaded in engine.installed.lock().values_mut().flatten() {
                loaded.1 = "/Users/me/my-extension".into();
            }
        }
        None
    });
    let synced = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        std::slice::from_ref(&wanted),
        &BTreeSet::new(),
    );
    assert!(
        synced.problems[0].contains(extensions::MOVED_FOLDER),
        "{:?}",
        synced.problems
    );
    let id = journal.lock().of("p")[0].id.clone();
    assert_eq!(
        *asked.lock(),
        vec![json!({ "id": id, "path": path_text(&wanted.path) })]
    );
    assert_eq!(journal.lock().of("p")[0].digest, "old");
}

#[test]
fn switching_between_crx_and_unpacked_is_refused_without_uninstalling() {
    let data = tempfile::tempdir().unwrap();
    let (engine, journal, wanted) = loaded_everywhere(data.path(), &["A"]);
    let id = journal.lock().of("p")[0].id.clone();
    let crx_store = format!("/profiles/A/Extensions/{id}/1.0");
    engine
        .installed
        .lock()
        .insert("A".into(), vec![(id.clone(), crx_store.clone())]);
    let mut prior = owned("p", "companion", "A", &id);
    prior.crx = true;
    journal.lock().record(prior.clone()).unwrap();
    let synced = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        &[wanted],
        &BTreeSet::new(),
    );
    assert!(
        synced
            .problems
            .iter()
            .any(|problem| problem.contains(FORMAT_CHANGED)),
        "{synced:?}"
    );
    for service in [
        extensions::INSTALL,
        extensions::RELOAD,
        extensions::UNINSTALL,
    ] {
        assert_eq!(engine.calls_to(service), 0, "{service}");
    }
    assert_eq!(engine.installed.lock()["A"], vec![(id, crx_store)]);
    assert_eq!(journal.lock().of("p"), vec![prior]);
}

#[test]
fn a_timed_out_crx_refresh_still_tracks_late_success_after_plugin_removal() {
    let data = tempfile::tempdir().unwrap();
    let (raw, target) = (
        [7u8; crx::ID_BYTES],
        staging::staged_dir(data.path(), "p", "tool")
            .unwrap()
            .with_extension("crx"),
    );
    let id = crx::encode_id(&raw);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, crx::package(&raw, b"zip")).unwrap();
    let journal = Mutex::new(Journal::in_memory());
    let mut prior = owned("p", "tool", "A", &id);
    prior.crx = true;
    journal.lock().record(prior).unwrap();
    let engine = FakeEngine::with_profiles(&["A"]);
    engine.installed.lock().insert(
        "A".into(),
        vec![(id.clone(), format!("/profiles/A/Extensions/{id}/1.0"))],
    );
    let captured = Mutex::new(BTreeSet::new());
    struct Capture<'a>(&'a FakeEngine, &'a Mutex<BTreeSet<String>>);
    impl extensions::ExtensionHost for Capture<'_> {
        fn profiles(&self) -> Vec<String> {
            self.0.profiles()
        }
        fn call(
            &self,
            p: &str,
            s: &str,
            a: serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            self.0.call(p, s, a)
        }
        fn call_pending(
            &self,
            _: &str,
            _: &str,
            _: serde_json::Value,
            _: &super::staging::Pending,
            preexisting: &BTreeSet<String>,
        ) -> Result<serde_json::Value, String> {
            *self.1.lock() = preexisting.clone();
            Err(super::lane::TIMED_OUT.into())
        }
    }
    let host = Capture(engine.as_ref(), &captured);
    let wanted = [Wanted {
        name: "tool".into(),
        path: target,
        crx: true,
        digest: "new".into(),
    }];
    extensions::sync(&host, &journal, data.path(), "p", &wanted, &BTreeSet::new());
    let preexisting = captured.lock().clone();
    assert!(!preexisting.contains(&id));
    let slot = journal.lock().pending()[0].clone();
    let tag = journal.lock().slot_tag(&slot);
    extensions::remove_all(&host, &journal, data.path(), "p");
    journal
        .lock()
        .land_late(
            &slot,
            tag,
            &id,
            preexisting.contains(&id),
            super::extensions_round::now_ms(),
        )
        .unwrap();
    assert!(
        journal
            .lock()
            .pending()
            .iter()
            .any(|p| p.landed && p.expected_id.as_deref() == Some(id.as_str()))
    );
}
