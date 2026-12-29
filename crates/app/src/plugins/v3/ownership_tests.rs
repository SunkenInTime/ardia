use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde_json::json;

use super::crx;
use super::extensions::{self, Wanted};
use super::extensions_round::{now_ms, path_text};
use super::fake_engine::{FakeEngine, fake_id, owned, wanted_at, write};
use super::journal::{TOO_LARGE, encoded};
use super::staging::{self, Journal, Pending};

const BUSY: &str = "the engine is busy";

fn unpacked(data: &Path, manifest: &str) -> Wanted {
    let target = staging::staged_dir(data, "p", "companion").unwrap();
    write(&target.join("manifest.json"), manifest);
    wanted_at("companion", &target, false)
}

fn break_journal_on_install(engine: &FakeEngine, file: PathBuf) {
    engine.on_call(move |_, _, service, _| {
        if service == extensions::INSTALL {
            let _ = std::fs::remove_file(&file);
            std::fs::create_dir_all(&file).unwrap();
        }
        None
    });
}

fn crx_wanted(data: &Path, raw: &[u8; 16]) -> Wanted {
    let target = staging::staged_dir(data, "p", "tool")
        .unwrap()
        .with_extension("crx");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, crx::package(raw, b"zip")).unwrap();
    Wanted {
        name: "tool".into(),
        digest: staging::digest(&target),
        path: target,
        crx: true,
    }
}

#[test]
fn a_crx_with_another_id_is_refused_before_install_and_undone_after() {
    let data = tempfile::tempdir().unwrap();
    let engine = FakeEngine::with_profiles(&["Default"]);
    let first = [1u8; 16];
    let journal = Mutex::new(Journal::in_memory());
    let keep = BTreeSet::new();
    let want = vec![crx_wanted(data.path(), &first)];
    let synced = extensions::sync(engine.as_ref(), &journal, data.path(), "p", &want, &keep);
    assert!(synced.problems.is_empty(), "{:?}", synced.problems);
    assert_eq!(journal.lock().of("p")[0].id, crx::encode_id(&first));

    engine.calls.lock().clear();
    let swapped = vec![crx_wanted(data.path(), &[2u8; 16])];
    let refused = extensions::sync(engine.as_ref(), &journal, data.path(), "p", &swapped, &keep);
    assert!(refused.problems[0].contains(extensions::OTHER_ID));
    assert!(
        !engine
            .calls
            .lock()
            .iter()
            .any(|(_, service)| service == extensions::INSTALL_CRX)
    );
    assert_eq!(engine.ids("Default"), vec![crx::encode_id(&first)]);

    let fresh = FakeEngine::with_profiles(&["Default"]);
    fresh.on_call(|engine, profile, service, _| {
        (service == extensions::INSTALL_CRX).then(|| {
            let id = fake_id("something else");
            engine.load(profile, &id, "x");
            Ok(json!({ "id": id }))
        })
    });
    let journal = Mutex::new(Journal::in_memory());
    let rolled = extensions::sync(fresh.as_ref(), &journal, data.path(), "p", &want, &keep);
    assert_eq!(rolled.problems.len(), 1, "{:?}", rolled.problems);
    assert!(journal.lock().of("p").is_empty());
    assert!(
        fresh.ids("Default").is_empty(),
        "the stray install is removed"
    );
}

#[test]
fn an_unpacked_extension_with_a_users_manifest_key_is_refused_before_install() {
    let data = tempfile::tempdir().unwrap();
    let staged = staging::staged_dir(data.path(), "p", "pinned").unwrap();
    std::fs::create_dir_all(&staged).unwrap();
    let pem =
        "-----BEGIN PUBLIC KEY-----\nc2FtcGxlLXB1YmxpYy1rZXktYnl0ZXM=\n-----END PUBLIC KEY-----";
    std::fs::write(
        staged.join("manifest.json"),
        json!({ "manifest_version": 3, "name": "Pinned", "version": "1.0", "key": pem })
            .to_string(),
    )
    .unwrap();
    let expected = crx::id_from_manifest_key(&staged).unwrap().unwrap();
    let engine = FakeEngine::with_profiles(&["Default"]);
    engine.installed.lock().insert(
        "Default".into(),
        vec![(expected.clone(), "/user/ext".into())],
    );
    let journal = Mutex::new(Journal::in_memory());
    let want = vec![Wanted {
        name: "pinned".into(),
        digest: staging::digest(&staged),
        path: staged,
        crx: false,
    }];
    let synced = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        &want,
        &BTreeSet::new(),
    );
    assert!(synced.problems[0].contains(extensions::ALREADY_HAD));
    assert!(
        !engine
            .calls
            .lock()
            .iter()
            .any(|(_, service)| service == extensions::INSTALL)
    );
    assert!(journal.lock().of("p").is_empty());
    assert_eq!(engine.ids("Default"), vec![expected]);
}

#[test]
fn a_crx_the_user_already_had_is_never_adopted_or_removed() {
    let plugin = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let raw = [7u8; 16];
    std::fs::create_dir_all(plugin.path()).unwrap();
    std::fs::write(plugin.path().join("tool.crx"), crx::package(&raw, b"zip")).unwrap();
    let engine = FakeEngine::with_profiles(&["Default"]);
    let theirs = crx::encode_id(&raw);
    engine.installed.lock().insert(
        "Default".into(),
        vec![(theirs.clone(), "/chromium/Extensions/x".into())],
    );
    let target = staging::staged_dir(data.path(), "p", "tool")
        .unwrap()
        .with_extension("crx");
    staging::stage(plugin.path(), "tool.crx", &target).unwrap();
    let journal = Mutex::new(Journal::in_memory());
    let want = vec![Wanted {
        name: "tool".into(),
        digest: staging::digest(&target),
        path: target,
        crx: true,
    }];
    let synced = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        &want,
        &BTreeSet::new(),
    );
    assert!(synced.installed.is_empty());
    assert_eq!(synced.problems.len(), 1);
    assert!(synced.problems[0].contains(extensions::ALREADY_HAD));
    assert!(
        !engine
            .calls
            .lock()
            .iter()
            .any(|(_, service)| service == extensions::INSTALL_CRX),
        "the package is refused before the engine installs anything"
    );
    assert!(journal.lock().of("p").is_empty());
    extensions::remove_all(engine.as_ref(), &journal, data.path(), "p");
    assert_eq!(engine.ids("Default"), vec![theirs]);
}

fn crx_target(data: &Path) -> PathBuf {
    staging::staged_dir(data, "p", "tool")
        .unwrap()
        .with_extension("crx")
}

fn store_path(id: &str) -> String {
    format!("/Users/me/Library/Application Support/Ardia/Default/Extensions/{id}/1.0_0")
}

#[test]
fn an_unconfirmed_crx_record_never_adopts_the_users_own_copy() {
    for stale in [true, false] {
        let data = tempfile::tempdir().unwrap();
        let raw = [5u8; crx::ID_BYTES];
        let id = crx::encode_id(&raw);
        let target = crx_target(data.path());
        write(&target, &crx::package(&raw, b"zip"));
        let engine = FakeEngine::with_profiles(&["Default"]);
        engine
            .installed
            .lock()
            .insert("Default".into(), vec![(id.clone(), store_path(&id))]);
        let journal = Mutex::new(Journal::in_memory());
        let since_ms = if stale {
            now_ms() - staging::PENDING_TTL_MS - 1
        } else {
            now_ms()
        };
        journal
            .lock()
            .begin(Pending {
                plugin: "p".into(),
                name: "tool".into(),
                profile: "Default".into(),
                expected_id: Some(id.clone()),
                path: path_text(&target),
                crx: true,
                discard: false,
                landed: false,
                since_ms,
            })
            .unwrap();
        let wanted = vec![Wanted {
            name: "tool".into(),
            digest: "d".into(),
            path: target,
            crx: true,
        }];
        let keep = BTreeSet::new();
        let synced = extensions::sync(engine.as_ref(), &journal, data.path(), "p", &wanted, &keep);
        assert!(synced.installed.is_empty(), "{:?}", synced.problems);
        assert!(!journal.lock().owns("Default", &id), "stale: {stale}");
        assert_eq!(journal.lock().pending().is_empty(), stale);
        extensions::remove_all(engine.as_ref(), &journal, data.path(), "p");
        assert_eq!(engine.ids("Default"), vec![id], "the user's copy stays");
        assert!(
            !engine
                .calls
                .lock()
                .iter()
                .any(|(_, service)| service == extensions::UNINSTALL
                    || service == extensions::INSTALL_CRX)
        );
    }
}

#[test]
fn an_install_the_journal_cannot_record_is_undone() {
    let data = tempfile::tempdir().unwrap();
    let wanted = unpacked(
        data.path(),
        r#"{"manifest_version":3,"name":"E","version":"1"}"#,
    );
    let engine = FakeEngine::with_profiles(&["Default"]);
    let file = staging::root(data.path()).join(staging::JOURNAL_FILE);
    break_journal_on_install(&engine, file);
    let journal = Mutex::new(Journal::load(data.path()));
    let done = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        std::slice::from_ref(&wanted),
        &BTreeSet::new(),
    );
    assert_eq!(engine.total(), 0, "the unrecorded install is removed");
    assert!(
        done.problems
            .iter()
            .any(|problem| problem.contains("so it was removed")),
        "{:?}",
        done.problems
    );
    assert!(journal.lock().of("p").is_empty());
    assert!(done.installed.is_empty());
}

#[test]
fn an_undo_that_fails_is_reported_and_cleaned_up_later() {
    let data = tempfile::tempdir().unwrap();
    let wanted = unpacked(
        data.path(),
        r#"{"manifest_version":3,"name":"E","version":"1"}"#,
    );
    let engine = FakeEngine::with_profiles(&["Default"]);
    let file = staging::root(data.path()).join(staging::JOURNAL_FILE);
    break_journal_on_install(&engine, file.clone());
    engine.refuse(extensions::UNINSTALL, BUSY);
    let journal = Mutex::new(Journal::load(data.path()));
    let done = extensions::sync(
        engine.as_ref(),
        &journal,
        data.path(),
        "p",
        std::slice::from_ref(&wanted),
        &BTreeSet::new(),
    );
    assert_eq!(engine.total(), 1);
    assert!(
        done.problems
            .iter()
            .any(|problem| problem.contains("removing it failed")
                && !problem.contains("so it was removed")),
        "{:?}",
        done.problems
    );
    let left = journal.lock().pending_of("p");
    assert_eq!(left.len(), 1);
    assert!(left[0].discard && left[0].expected_id.as_deref() == Some(&*engine.ids("Default")[0]));

    std::fs::remove_dir_all(&file).unwrap();
    *engine.hook.lock() = None;
    engine.allow(extensions::UNINSTALL);
    let later = extensions::remove_all(engine.as_ref(), &journal, data.path(), "p");
    assert!(later.problems.is_empty(), "{:?}", later.problems);
    assert_eq!(engine.total(), 0, "the retried cleanup removes it");
    assert!(journal.lock().pending().is_empty());
}

#[test]
fn a_discard_record_never_uninstalls_an_unpacked_copy_from_another_folder() {
    let data = tempfile::tempdir().unwrap();
    let staged = staging::staged_dir(data.path(), "p", "companion").unwrap();
    for (listed, removed) in [
        ("/Users/me/dev/ext".to_owned(), false),
        (path_text(&staged), true),
    ] {
        let stray = fake_id("stray");
        let engine = FakeEngine::with_profiles(&["Default"]);
        engine
            .installed
            .lock()
            .insert("Default".into(), vec![(stray.clone(), listed.clone())]);
        let journal = Mutex::new(Journal::in_memory());
        journal
            .lock()
            .begin(Pending {
                plugin: "p".into(),
                name: "companion".into(),
                profile: "Default".into(),
                expected_id: Some(stray),
                path: path_text(&staged),
                crx: false,
                discard: true,
                landed: false,
                since_ms: now_ms(),
            })
            .unwrap();
        extensions::remove_all(engine.as_ref(), &journal, data.path(), "p");
        let uninstalls = engine
            .calls
            .lock()
            .iter()
            .filter(|(_, service)| service == extensions::UNINSTALL)
            .count();
        assert_eq!(uninstalls, usize::from(removed), "{listed}");
        assert_eq!(engine.ids("Default").is_empty(), removed, "{listed}");
        assert!(!journal.lock().pending().iter().any(|entry| entry.discard));
    }
}

fn filler(index: usize, path: usize) -> Pending {
    Pending {
        plugin: "filler".into(),
        name: format!("n{index}"),
        profile: "Default".into(),
        expected_id: None,
        path: "x".repeat(path),
        crx: false,
        discard: false,
        landed: false,
        since_ms: 0,
    }
}

fn size(journal: &Journal, extra: &[Pending]) -> usize {
    let mut pending = journal.pending().to_vec();
    pending.extend_from_slice(extra);
    encoded(journal.all(), &pending).map_or(usize::MAX, |bytes| bytes.len())
}

fn fill(journal: &mut Journal, leave: usize) {
    let cap = staging::MAX_JOURNAL_BYTES as usize;
    let mut index = 0;
    loop {
        let room = cap - size(journal, &[]) - leave;
        if room == 0 {
            return;
        }
        let overhead = size(journal, &[filler(index, 0)]) - size(journal, &[]);
        let spare = room - overhead;
        let path = if spare > staging::MAX_PENDING_PATH + overhead {
            staging::MAX_PENDING_PATH
        } else if spare <= staging::MAX_PENDING_PATH {
            spare
        } else {
            spare - overhead - 100
        };
        journal.begin(filler(index, path)).unwrap();
        index += 1;
    }
}

#[test]
fn a_cleanup_record_that_cannot_fit_keeps_the_original_entry() {
    let mut journal = Journal::in_memory();
    let entry = Pending {
        plugin: "p".into(),
        name: "companion".into(),
        profile: "Default".into(),
        expected_id: None,
        path: "/data/PluginExtensions/p/companion".into(),
        crx: false,
        discard: false,
        landed: false,
        since_ms: now_ms(),
    };
    journal.begin(entry.clone()).unwrap();
    fill(&mut journal, 8);
    let before = journal.pending().to_vec();
    let discard = Pending {
        discard: true,
        expected_id: Some(fake_id("stray")),
        ..entry.clone()
    };
    assert_eq!(
        journal.swap_pending(&entry, discard),
        Err(TOO_LARGE.to_owned())
    );
    assert_eq!(journal.pending(), before.as_slice(), "nothing is erased");
}

#[test]
fn an_undo_near_the_journal_cap_still_leaves_a_cleanup_record() {
    let data = tempfile::tempdir().unwrap();
    let raw = [9u8; crx::ID_BYTES];
    let target = staging::staged_dir(data.path(), "p", "tool")
        .unwrap()
        .with_extension("crx");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, crx::package(&raw, b"zip")).unwrap();
    let stray = fake_id("stray crx");
    let host = FakeEngine::with_profiles(&["Default"]);
    host.refuse(extensions::UNINSTALL, BUSY);
    let answer = stray.clone();
    host.on_call(move |_, _, service, _| {
        (service == extensions::INSTALL_CRX).then(|| Ok(json!({ "id": answer })))
    });
    let slot = Pending {
        plugin: "p".into(),
        name: "tool".into(),
        profile: "Default".into(),
        expected_id: Some(crx::encode_id(&raw)),
        path: path_text(&target),
        crx: true,
        discard: false,
        landed: false,
        since_ms: now_ms(),
    };
    let mut filled = Journal::in_memory();
    let slot_bytes = size(&filled, std::slice::from_ref(&slot)) - size(&filled, &[]);
    fill(&mut filled, slot_bytes + slot_bytes / 2);
    let fillers = filled.pending().len();
    let journal = Mutex::new(filled);
    let wanted = vec![Wanted {
        name: "tool".into(),
        digest: "d".into(),
        path: target,
        crx: true,
    }];
    let synced = extensions::sync(
        host.as_ref(),
        &journal,
        data.path(),
        "p",
        &wanted,
        &BTreeSet::new(),
    );
    let journal = journal.lock();
    let kept: Vec<&Pending> = journal
        .pending()
        .iter()
        .filter(|entry| entry.plugin == "p")
        .collect();
    assert_eq!(kept.len(), 1, "{:?}", synced.problems);
    assert!(kept[0].discard && kept[0].expected_id.as_deref() == Some(stray.as_str()));
    assert_eq!(journal.pending().len(), fillers + 1);
}

#[test]
fn a_journal_write_over_the_load_cap_is_refused_and_nothing_is_lost() {
    let data = tempfile::tempdir().unwrap();
    let mut journal = Journal::load(data.path());
    journal
        .record(owned("p", "companion", "Default", &fake_id("kept")))
        .unwrap();
    let long = "x".repeat(staging::MAX_PENDING_PATH);
    let mut refused = None;
    for index in 0..1000 {
        let entry = Pending {
            plugin: "p".into(),
            name: format!("n{index}"),
            profile: "Default".into(),
            expected_id: None,
            path: long.clone(),
            crx: false,
            discard: false,
            landed: false,
            since_ms: 0,
        };
        if let Err(problem) = journal.begin(entry) {
            refused = Some((index, problem));
            break;
        }
    }
    let (index, problem) = refused.expect("the journal stops growing at its cap");
    assert_eq!(problem, TOO_LARGE);
    assert_eq!(
        journal.pending().len(),
        index,
        "the refused entry isn't kept"
    );
    let file = staging::root(data.path()).join(staging::JOURNAL_FILE);
    assert!(std::fs::metadata(&file).unwrap().len() <= staging::MAX_JOURNAL_BYTES);
    let reloaded = Journal::load(data.path());
    assert_eq!(reloaded.pending().len(), index, "the file still loads");
    assert_eq!(reloaded.of("p").len(), 1);
}

#[test]
fn journals_written_before_install_tracking_still_load() {
    let data = tempfile::tempdir().unwrap();
    write(
        &staging::root(data.path()).join(staging::JOURNAL_FILE),
        &json!({ "version": 1, "owned": [{ "plugin": "p", "name": "companion", "profile": "Default", "id": fake_id("x") }] }).to_string(),
    );
    let journal = Journal::load(data.path());
    assert_eq!(journal.of("p").len(), 1);
    assert!(!journal.of("p")[0].crx);
    assert!(journal.pending().is_empty());
}

#[test]
fn an_install_cut_short_by_a_crash_is_adopted_while_wanted_and_removed_otherwise() {
    for wanted in [true, false] {
        let data = tempfile::tempdir().unwrap();
        let want = unpacked(
            data.path(),
            r#"{"manifest_version":3,"name":"E","version":"1"}"#,
        );
        let slot = path_text(&want.path);
        let id = crx::unpacked_id(&want.path, &want.path).unwrap();
        let engine = FakeEngine::with_profiles(&["Default"]);
        engine.load("Default", &id, &slot);
        let journal = Mutex::new(Journal::load(data.path()));
        journal
            .lock()
            .begin(Pending {
                plugin: "p".into(),
                name: "companion".into(),
                profile: "Default".into(),
                expected_id: None,
                path: slot,
                crx: false,
                discard: false,
                landed: false,
                since_ms: now_ms(),
            })
            .unwrap();
        let after_crash = Mutex::new(Journal::load(data.path()));
        assert_eq!(
            after_crash.lock().pending().len(),
            1,
            "the record is on disk"
        );
        let declared = if wanted { vec![want] } else { Vec::new() };
        let synced = extensions::sync(
            engine.as_ref(),
            &after_crash,
            data.path(),
            "p",
            &declared,
            &BTreeSet::new(),
        );
        assert!(synced.problems.is_empty(), "{:?}", synced.problems);
        assert!(after_crash.lock().pending().is_empty());
        assert_eq!(after_crash.lock().owns("Default", &id), wanted);
        assert_eq!(
            engine.ids("Default"),
            if wanted { vec![id] } else { vec![] }
        );
        assert_eq!(engine.calls_to(extensions::INSTALL), 0);
    }
}
