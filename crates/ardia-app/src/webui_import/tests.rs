use super::*;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

const NOW: i64 = 1_795_660_000_000;

pub(crate) fn session(version: Option<u64>) -> String {
    let mut doc: serde_json::Value = serde_json::from_str(include_str!(
        "../../../ardia-state/tests/fixtures/session-v11.json"
    ))
    .unwrap();
    for key in ["windows", "tabs", "groups", "splits"] {
        let listed = doc[key].as_array().cloned().unwrap_or_default();
        doc[key] = serde_json::Value::Object(
            listed
                .into_iter()
                .map(|row| (row["id"].as_str().unwrap().to_owned(), row))
                .collect(),
        );
    }
    match version {
        Some(version) => doc["version"] = version.into(),
        None => {
            doc.as_object_mut().unwrap().remove("version");
        }
    }
    doc.to_string()
}

fn webui_profile(files: &[(&str, &str)]) -> tempfile::TempDir {
    let engine = tempfile::tempdir().unwrap();
    std::fs::write(engine.path().join("Local State"), "{}").unwrap();
    let documents = documents_of(engine.path());
    std::fs::create_dir_all(&documents).unwrap();
    for (name, body) in files {
        std::fs::write(documents.join(name), body).unwrap();
    }
    engine
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn snapshot(dir: &Path) -> Vec<(String, Option<Vec<u8>>)> {
    let mut seen = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let relative = path
                .strip_prefix(dir)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                seen.push((relative, None));
                folders.push(path);
            } else {
                seen.push((relative, Some(std::fs::read(&path).unwrap())));
            }
        }
    }
    seen.sort();
    seen
}

fn set_aside(data: &Path, stamp: u128) -> PathBuf {
    data.join(crate::adopt::BACKUPS_DIR)
        .join(format!("{KEPT_ASIDE_PREFIX}{stamp}"))
}

#[cfg(unix)]
#[test]
fn only_listed_documents_are_carried_and_the_session_is_renamed() {
    let current = session(Some(11));
    let engine = webui_profile(&[
        (WEBUI_SESSION, &current),
        ("onboarding.json", r#"{"done":true}"#),
        ("live.canonical.json", r#"{"payload":{}}"#),
        ("sync-state.nns", "state"),
        ("pins-backup-1795660000000.json", "{}"),
        ("shell-recovery.json", "{}"),
        ("linux-fresh-profile.json", "{}"),
        (".hidden.json", "{}"),
        ("ardia.lock", "legacy lock"),
        ("gpui-adopted.json", "{}"),
        (MARKER_FILE, "{}"),
    ]);
    let data = tempfile::tempdir().unwrap();
    assert_eq!(
        import(engine.path(), data.path(), 7).unwrap(),
        Imported::Done {
            files: 5,
            kept_aside: None
        }
    );
    assert_eq!(read(data.path(), SESSION), current);
    assert_eq!(read(data.path(), "onboarding.json"), r#"{"done":true}"#);
    assert_eq!(read(data.path(), "sync-state.nns"), "state");
    assert_eq!(read(data.path(), "pins-backup-1795660000000.json"), "{}");
    for private in [SESSION, "onboarding.json", "sync-state.nns"] {
        let mode = std::fs::metadata(data.path().join(private)).unwrap().mode();
        assert_eq!(mode & 0o777, 0o600, "{private} is readable by others");
    }
    for left in [
        WEBUI_SESSION,
        "shell-recovery.json",
        "linux-fresh-profile.json",
        ".hidden.json",
        "ardia.lock",
        "gpui-adopted.json",
        STAGING_DIR,
    ] {
        assert!(!data.path().join(left).exists(), "{left} was carried");
    }
    assert!(has_valid_marker(data.path()));
    let marker: serde_json::Value = serde_json::from_str(&read(data.path(), MARKER_FILE)).unwrap();
    assert_eq!(marker["importedAt"], 7);
    assert_eq!(marker["files"].as_array().unwrap().len(), 5);
    assert_eq!(read(&documents_of(engine.path()), WEBUI_SESSION), current);
}

#[test]
fn only_supported_document_names_are_importable() {
    for name in [
        WEBUI_SESSION,
        "onboarding.json",
        "sync-state.nns",
        "bangs.txt",
        "pins-backup.json",
        "pins-backup-1795660000000.json",
        "pins-backup-1795660000000-3.json",
    ] {
        assert!(importable(name), "{name}");
    }
    for name in [
        SESSION,
        "ardia.lock",
        "ardia.lock.pid",
        MARKER_FILE,
        "gpui-adopted.json",
        crate::adopt::BACKUPS_DIR,
        "shell-recovery.json",
        "pins-backup-.json",
        "pins-backup-1x.json",
        "pins-backup-1-.json",
        "pins-backup--3.json",
        "pins-backup-1-2-3.json",
        "session.json.tmp",
        ".linux-session.json",
    ] {
        assert!(!importable(name), "{name}");
    }
    assert_eq!(LINUX.target_name(WEBUI_SESSION), SESSION);
    assert_eq!(LINUX.target_name("onboarding.json"), "onboarding.json");
}

#[cfg(unix)]
#[test]
fn a_legacy_ardia_lock_never_replaces_the_live_one() {
    let engine = webui_profile(&[
        (WEBUI_SESSION, &session(Some(11))),
        ("ardia.lock", "legacy lock"),
    ]);
    let data = tempfile::tempdir().unwrap();
    let lock = data.path().join(crate::instance::LOCK_FILE);
    std::fs::write(&lock, "live lock").unwrap();
    let inode = std::fs::metadata(&lock).unwrap().ino();
    assert!(matches!(
        import(engine.path(), data.path(), 3).unwrap(),
        Imported::Done { files: 1, .. }
    ));
    assert_eq!(std::fs::metadata(&lock).unwrap().ino(), inode);
    assert_eq!(read(data.path(), crate::instance::LOCK_FILE), "live lock");
    assert!(!data.path().join(crate::adopt::BACKUPS_DIR).exists());
}

#[test]
fn an_earlier_session_with_or_without_a_version_loads_whole_as_the_primary_session() {
    for (version, loaded_from) in [(Some(11), 11), (None, UNSTAMPED_SESSION_VERSION)] {
        let engine = webui_profile(&[(WEBUI_SESSION, &session(version))]);
        let data = tempfile::tempdir().unwrap();
        import(engine.path(), data.path(), 4).unwrap();
        let saved: serde_json::Value = serde_json::from_str(&read(data.path(), SESSION)).unwrap();
        assert_eq!(saved["version"], loaded_from);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(data.path().join(SESSION))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "the imported session stays private");
        }
        let (state, report, _) = ardia_state::store::load_state(
            &ardia_state::persistence::DataDir::new(data.path()),
            ardia_state::persistence::session::LoadOptions::default(),
            NOW,
        );
        assert_eq!(
            report.source,
            ardia_state::persistence::session::SessionSource::Primary
        );
        assert_eq!(report.from_version, Some(loaded_from));
        assert_eq!(report.dropped_rows, 0);
        assert_eq!(state.persisted.row_tables, version.is_some());
    }
}

#[test]
fn a_source_document_that_cant_be_carried_changes_nothing_and_the_next_start_retries() {
    for (name, body, oversized) in [
        (
            WEBUI_SESSION,
            r#"{"version":11,"windows":"not rows"}"#,
            false,
        ),
        (WEBUI_SESSION, r#"{"version":99,"windows":{}}"#, false),
        (WEBUI_SESSION, "not json", false),
        (WEBUI_SESSION, "[]", false),
        ("onboarding.json", "", true),
    ] {
        let engine = webui_profile(&[(WEBUI_SESSION, &session(Some(11))), (name, body)]);
        if oversized {
            std::fs::File::create(documents_of(engine.path()).join(name))
                .unwrap()
                .set_len(MAX_FILE + 1)
                .unwrap();
        }
        let data = tempfile::tempdir().unwrap();
        std::fs::write(data.path().join(SESSION), "fresh session").unwrap();
        std::fs::write(data.path().join("onboarding.json"), "fresh onboarding").unwrap();
        let before = snapshot(data.path());
        let result = import(engine.path(), data.path(), 5);
        assert!(
            matches!(result, Err(Failure::Untouched(_))),
            "{name} {body}: {result:?}"
        );
        assert_eq!(snapshot(data.path()), before, "{name} {body}");
        assert!(!has_valid_marker(data.path()));
    }
}

#[cfg(unix)]
#[test]
fn a_document_that_cant_be_read_leaves_the_folder_as_it_was_and_the_next_start_retries() {
    use std::os::unix::fs::PermissionsExt;
    let current = session(Some(11));
    let engine = webui_profile(&[(WEBUI_SESSION, &current), ("telemetry.json", "{}")]);
    let blocked = documents_of(engine.path()).join("telemetry.json");
    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&blocked).is_ok() {
        return;
    }
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join(SESSION), "mine").unwrap();
    let before = snapshot(data.path());
    assert!(matches!(
        import(engine.path(), data.path(), 3),
        Err(Failure::Untouched(_))
    ));
    assert_eq!(snapshot(data.path()), before);
    std::fs::set_permissions(&blocked, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(matches!(
        import(engine.path(), data.path(), 4).unwrap(),
        Imported::Done { files: 2, .. }
    ));
    assert_eq!(read(data.path(), SESSION), current);
}

#[test]
fn a_fresh_start_of_the_new_app_is_kept_aside_not_lost_and_the_import_runs_once() {
    let current = session(Some(11));
    let engine = webui_profile(&[
        (WEBUI_SESSION, &current),
        ("onboarding.json", r#"{"done":true}"#),
    ]);
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join(SESSION), r#"{"version":11,"fresh":true}"#).unwrap();
    std::fs::write(data.path().join("onboarding.json"), r#"{"fresh":true}"#).unwrap();
    std::fs::write(data.path().join("downloads.json"), "[]").unwrap();
    assert_eq!(
        import(engine.path(), data.path(), 9).unwrap(),
        Imported::Done {
            files: 2,
            kept_aside: Some(set_aside(data.path(), 9))
        }
    );
    let aside = set_aside(data.path(), 9);
    assert_eq!(read(&aside, SESSION), r#"{"version":11,"fresh":true}"#);
    assert_eq!(read(&aside, "onboarding.json"), r#"{"fresh":true}"#);
    assert_eq!(read(data.path(), SESSION), current);
    assert_eq!(read(data.path(), "downloads.json"), "[]");
    std::fs::write(data.path().join(SESSION), "later").unwrap();
    assert_eq!(
        import(engine.path(), data.path(), 10).unwrap(),
        Imported::AlreadyImported
    );
    assert_eq!(read(data.path(), SESSION), "later");
}

#[test]
fn a_profile_without_a_saved_session_imports_nothing_and_leaves_no_marker() {
    let engine = webui_profile(&[("onboarding.json", "{}")]);
    let data = tempfile::tempdir().unwrap();
    assert_eq!(
        import(engine.path(), data.path(), 1).unwrap(),
        Imported::NothingToImport
    );
    assert_eq!(std::fs::read_dir(data.path()).unwrap().count(), 0);
    let none = tempfile::tempdir().unwrap();
    assert_eq!(
        import(&none.path().join("missing"), data.path(), 1).unwrap(),
        Imported::NothingToImport
    );
}

#[cfg(unix)]
#[test]
fn a_linked_document_or_documents_folder_is_not_followed() {
    let engine = webui_profile(&[(WEBUI_SESSION, &session(Some(11)))]);
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret"), "outside").unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("secret"),
        documents_of(engine.path()).join("telemetry.json"),
    )
    .unwrap();
    let data = tempfile::tempdir().unwrap();
    assert!(matches!(
        import(engine.path(), data.path(), 5).unwrap(),
        Imported::Done { files: 1, .. }
    ));
    assert!(!data.path().join("telemetry.json").exists());

    let linked_engine = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(linked_engine.path().join(HOST_PROFILE)).unwrap();
    std::os::unix::fs::symlink(
        documents_of(engine.path()),
        documents_of(linked_engine.path()),
    )
    .unwrap();
    let other = tempfile::tempdir().unwrap();
    assert_eq!(
        import(linked_engine.path(), other.path(), 6).unwrap(),
        Imported::NothingToImport
    );
}

#[cfg(unix)]
#[test]
fn a_data_folder_that_resolves_into_the_earlier_profile_is_refused_before_anything_changes() {
    let current = session(Some(11));
    let engine = webui_profile(&[(WEBUI_SESSION, &current), ("onboarding.json", "{}")]);
    let links = tempfile::tempdir().unwrap();
    for (name, target) in [
        ("into-documents", documents_of(engine.path())),
        ("into-profile", engine.path().join(HOST_PROFILE)),
        ("the-profile", engine.path().to_path_buf()),
    ] {
        let linked = links.path().join(name);
        std::os::unix::fs::symlink(&target, &linked).unwrap();
        let before = snapshot(engine.path());
        assert!(overlapping(engine.path(), &linked), "{name}");
        let result = import(engine.path(), &linked, 8);
        assert!(
            matches!(result, Err(Failure::Untouched(_))),
            "{name}: {result:?}"
        );
        assert_eq!(snapshot(engine.path()), before, "{name} changed the source");
    }
    let apart = tempfile::tempdir().unwrap();
    assert!(!overlapping(engine.path(), apart.path()));
    assert!(overlapping(engine.path(), &engine.path().join("gpui-data")));
}

#[test]
fn a_telemetry_choice_the_new_app_already_has_is_never_replaced_by_the_earlier_one() {
    let current = session(Some(11));
    let engine = webui_profile(&[
        (WEBUI_SESSION, &current),
        ("telemetry.json", r#"{"version":2,"sharing":true}"#),
        ("telemetry-queue.json", "events the earlier app queued"),
        ("telemetry-daily.json", "the earlier app's daily state"),
    ]);
    let data = tempfile::tempdir().unwrap();
    std::fs::write(
        data.path().join("telemetry.json"),
        r#"{"version":2,"sharing":false}"#,
    )
    .unwrap();
    std::fs::write(
        data.path().join("telemetry-queue.json"),
        "the new app's queue",
    )
    .unwrap();
    assert!(matches!(
        import(engine.path(), data.path(), 134).unwrap(),
        Imported::Done { files: 1, .. }
    ));
    assert_eq!(
        read(data.path(), "telemetry.json"),
        r#"{"version":2,"sharing":false}"#
    );
    assert_eq!(
        read(data.path(), "telemetry-queue.json"),
        "the new app's queue"
    );
    assert!(!data.path().join("telemetry-daily.json").exists());
    assert_eq!(read(data.path(), SESSION), current);
}

fn three_documents() -> (tempfile::TempDir, String) {
    let current = session(Some(11));
    let engine = webui_profile(&[
        (WEBUI_SESSION, &current),
        ("onboarding.json", r#"{"done":true}"#),
        ("sync-state.nns", "state"),
    ]);
    (engine, current)
}

fn fresh_nightly_start() -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join(SESSION), "fresh session").unwrap();
    std::fs::write(data.path().join("onboarding.json"), "fresh onboarding").unwrap();
    std::fs::write(data.path().join("downloads.json"), "[]").unwrap();
    data
}

const ASIDE_MOVES: usize = 2;
const MOVES_IN: usize = 3;
const FIRST_MOVE_IN: usize = ASIDE_MOVES + 3;
const MARKER_STEP: usize = FIRST_MOVE_IN + MOVES_IN;
const AFTER_MARKER: usize = MARKER_STEP + 1;

fn documents(data: &Path) -> Vec<(String, Vec<u8>)> {
    snapshot(data)
        .into_iter()
        .filter_map(|(name, bytes)| Some((name.replace('\\', "/"), bytes?)))
        .filter(|(name, _)| LINUX.places(name) || WINDOWS.places(name))
        .collect()
}

#[test]
fn a_crash_or_failure_at_any_step_loses_nothing_and_the_next_start_finishes_the_import() {
    let (engine, current) = three_documents();
    for step in 1..=AFTER_MARKER {
        for crashes in [true, false] {
            let data = fresh_nightly_start();
            let hook = |at: usize| -> std::io::Result<()> {
                if at != step {
                    return Ok(());
                }
                if crashes {
                    panic!("the machine lost power at step {at}");
                }
                Err(std::io::Error::other("the disk filled"))
            };
            let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                import_with(&LINUX, engine.path(), data.path(), 21, &hook)
            }));
            let case = format!("step {step}, crash {crashes}");
            match stopped {
                Ok(Err(Failure::Untouched(_))) => {
                    assert!(!crashes && step <= MARKER_STEP, "{case}");
                    assert_eq!(
                        documents(data.path()),
                        documents(fresh_nightly_start().path())
                    );
                    assert!(!data.path().join(MOVING_FILE).exists(), "{case}");
                }
                Ok(result) => assert!(
                    !crashes && step == AFTER_MARKER && matches!(result, Ok(Imported::Done { .. })),
                    "{case}: {result:?}"
                ),
                Err(_) => assert!(crashes, "{case}"),
            }
            assert_eq!(
                has_valid_marker(data.path()),
                step > MARKER_STEP,
                "{case}: the marker must land only once every document is in place"
            );
            let next = import(engine.path(), data.path(), 22).unwrap();
            if step > MARKER_STEP {
                assert_eq!(next, Imported::AlreadyImported, "{case}");
            } else {
                assert!(matches!(next, Imported::Done { files: 3, .. }), "{case}");
            }
            assert_eq!(read(data.path(), SESSION), current, "{case}");
            assert_eq!(read(data.path(), "onboarding.json"), r#"{"done":true}"#);
            assert_eq!(read(data.path(), "sync-state.nns"), "state");
            assert_eq!(read(data.path(), "downloads.json"), "[]");
            if step <= MARKER_STEP {
                assert!(!data.path().join(STAGING_DIR).exists(), "{case}");
            }
            let kept: Vec<Vec<u8>> = snapshot(&data.path().join(crate::adopt::BACKUPS_DIR))
                .into_iter()
                .filter_map(|(_, bytes)| bytes)
                .collect();
            for original in ["fresh session", "fresh onboarding"] {
                assert!(
                    kept.contains(&original.as_bytes().to_vec()),
                    "{case}: {original} was lost"
                );
            }
        }
    }
}

fn without_a_profile(data: &Path) -> crate::cli::LaunchConfig {
    let crate::cli::CliOutcome::Run(config) =
        crate::cli::parse(["ardia".into(), "--data-dir".into(), data.into()], &|_| {
            None
        })
    else {
        panic!("a data folder launch runs");
    };
    assert_eq!(config.kept_engine_dir, None);
    *config
}

fn crash_at(step: usize) -> impl Fn(usize) -> std::io::Result<()> {
    move |at| match at == step {
        true => panic!("the machine lost power at step {at}"),
        false => Ok(()),
    }
}

fn crashes(earlier: &Earlier, root: &Path, data: &Path, step: usize) -> bool {
    let crash = crash_at(step);
    let import = || import_with(earlier, root, data, 31, &crash);
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(import)).is_err()
}

#[test]
fn a_stopped_import_is_finished_after_the_earlier_folder_is_gone() {
    for step in 1..=MARKER_STEP {
        for by_launch in [true, false] {
            let (engine, current) = three_documents();
            let data = fresh_nightly_start();
            assert!(crashes(&LINUX, engine.path(), data.path(), step));
            std::fs::remove_dir_all(documents_of(engine.path())).unwrap();
            if by_launch {
                import_for_start(&without_a_profile(data.path())).unwrap();
            } else {
                let done = import(engine.path(), data.path(), 32).unwrap();
                assert!(matches!(done, Imported::Done { files: 3, .. }), "{step}");
            }
            assert_eq!(read(data.path(), SESSION), current, "step {step}");
            assert_eq!(read(data.path(), "sync-state.nns"), "state");
            let aside = set_aside(data.path(), 31);
            assert_eq!(read(&aside, SESSION), "fresh session", "step {step}");
            assert!(has_valid_marker(data.path()), "step {step}");
            assert!(!data.path().join(MOVING_FILE).exists(), "step {step}");
            assert!(!data.path().join(STAGING_DIR).exists(), "step {step}");
        }
    }
}

#[test]
fn a_stopped_and_then_failing_import_opens_with_all_documents_or_none() {
    type Case = (&'static Earlier, fn() -> tempfile::TempDir);
    let cases: [Case; 2] = [
        (&LINUX, || three_documents().0),
        (&WINDOWS, || windows_profile().0),
    ];
    for (earlier, profile) in cases {
        let start = || {
            let data = fresh_nightly_start();
            if !earlier.sealed.is_empty() {
                std::fs::create_dir(data.path().join("Sync")).unwrap();
                std::fs::write(data.path().join("Sync/sync-key-x64.dpapi"), "older key").unwrap();
            }
            data
        };
        let before = documents(start().path());
        let whole = start();
        import_with(earlier, profile().path(), whole.path(), 30, &|_| Ok(())).unwrap();
        let after = documents(whole.path());
        let (mut opened_before, mut opened_after, mut refused) = (0, 0, 0);
        for stop in 1..12 {
            for fail in 1..12 {
                for undo_fails in [false, true] {
                    let case = format!("{}: {stop}, {fail}, {undo_fails}", earlier.app);
                    let (root, data) = (profile(), start());
                    if !crashes(earlier, root.path(), data.path(), stop) {
                        continue;
                    }
                    drop(root);
                    let failing = |at: usize| match at == fail || (undo_fails && at > fail) {
                        true => Err(std::io::Error::other("the disk filled")),
                        false => Ok(()),
                    };
                    let gone = Path::new("/gone/with/the/earlier/app");
                    let result = import_with(earlier, gone, data.path(), 32, &failing);
                    let now = documents(data.path());
                    match result {
                        Err(Failure::Unfinished(_)) => {
                            refused += 1;
                            assert!(undo_fails, "{case}");
                            assert!(data.path().join(earlier.moving).is_file(), "{case}");
                            let next = import_with(earlier, gone, data.path(), 33, &|_| Ok(()));
                            assert!(
                                matches!(next, Ok(Imported::Done { .. })),
                                "{case}: {next:?}"
                            );
                            assert_eq!(documents(data.path()), after, "{case}");
                        }
                        Err(Failure::Untouched(_)) => {
                            opened_before += 1;
                            assert_eq!(now, before, "{case}");
                            let backups = data.path().join(crate::adopt::BACKUPS_DIR);
                            let copies = backups.join(format!("{}31-copies", earlier.kept_aside));
                            let kept = documents(&copies);
                            assert!(!kept.is_empty(), "{case}");
                            assert!(kept.iter().all(|copy| after.contains(copy)), "{case}");
                            assert!(!data.path().join(earlier.moving).exists(), "{case}");
                        }
                        Ok(_) => {
                            opened_after += 1;
                            assert_eq!(now, after, "{case}");
                        }
                    }
                }
            }
        }
        assert!(
            opened_before > 0 && opened_after > 0 && refused > 0,
            "{}: {opened_before} before, {opened_after} after, {refused} refused",
            earlier.app
        );
    }
}

#[test]
fn a_stopped_import_that_lost_a_copy_is_put_back_and_started_again() {
    let whole = fresh_nightly_start();
    import(three_documents().0.path(), whole.path(), 30).unwrap();
    let after = documents(whole.path());
    let before = documents(fresh_nightly_start().path());
    let mut lost = 0;
    for step in 1..=MARKER_STEP {
        for name in [SESSION, "onboarding.json", "sync-state.nns"] {
            for source_is_gone in [true, false] {
                let (engine, _) = three_documents();
                let data = fresh_nightly_start();
                assert!(crashes(&LINUX, engine.path(), data.path(), step));
                if std::fs::remove_file(data.path().join(STAGING_DIR).join(name)).is_err() {
                    continue;
                }
                lost += 1;
                let case = format!("step {step}, {name}, gone {source_is_gone}");
                if source_is_gone {
                    import_for_start(&without_a_profile(data.path())).unwrap();
                    assert_eq!(documents(data.path()), before, "{case}");
                } else {
                    let done = import(engine.path(), data.path(), 35).unwrap();
                    assert!(matches!(done, Imported::Done { files: 3, .. }), "{case}");
                    assert_eq!(documents(data.path()), after, "{case}");
                    let aside = set_aside(data.path(), 35);
                    assert_eq!(read(&aside, SESSION), "fresh session", "{case}");
                }
                assert!(!data.path().join(MOVING_FILE).exists(), "{case}");
            }
        }
    }
    assert!(lost > 8, "only {lost} copies were lost");
}

#[cfg(unix)]
#[test]
fn a_link_in_the_way_is_kept_as_a_link_and_the_stopped_import_finishes() {
    let kept = tempfile::tempdir().unwrap();
    let target = kept.path().join("elsewhere.json");
    std::fs::write(&target, "elsewhere").unwrap();
    for step in 1..=MARKER_STEP {
        let (engine, current) = three_documents();
        let data = fresh_nightly_start();
        std::fs::remove_file(data.path().join(SESSION)).unwrap();
        std::os::unix::fs::symlink(&target, data.path().join(SESSION)).unwrap();
        assert!(crashes(&LINUX, engine.path(), data.path(), step));
        import_for_start(&without_a_profile(data.path())).unwrap();
        assert_eq!(read(data.path(), SESSION), current, "step {step}");
        let aside = set_aside(data.path(), 31).join(SESSION);
        assert_eq!(std::fs::read_link(aside).unwrap(), target, "step {step}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "elsewhere");
    }
}

#[cfg(unix)]
#[test]
fn a_linked_folder_in_the_copies_is_never_followed() {
    let (earlier, _) = windows_profile();
    let (data, outside) = (fresh_nightly_start(), tempfile::tempdir().unwrap());
    assert!(crashes(&WINDOWS, earlier.path(), data.path(), 1));
    std::fs::write(outside.path().join("sync-key-x64.dpapi"), "not Ardia's").unwrap();
    let copies = data.path().join(WINDOWS.staging).join("Sync");
    std::fs::remove_dir_all(&copies).unwrap();
    std::os::unix::fs::symlink(outside.path(), &copies).unwrap();
    let before = (snapshot(outside.path()), documents(data.path()));
    let refused = resume(&WINDOWS, data.path(), &|_| Ok(()));
    assert!(matches!(refused, Some(Err(Failure::Unfinished(_)))));
    assert_eq!((snapshot(outside.path()), documents(data.path())), before);
}

fn assert_a_power_loss_never_loses_a_moved_file(case: &str) {
    let (mut unsynced_entries, mut unsynced_moves) = (Vec::new(), Vec::new());
    let steps = super::moves::STEPS.take();
    assert!(!steps.is_empty(), "{case}");
    for (step, folder) in steps {
        match step {
            "made" => unsynced_entries.push(folder),
            "synced" => {
                unsynced_entries.retain(|made: &PathBuf| made.parent() != Some(&folder));
                unsynced_moves.retain(|file: &PathBuf| file.parent() != Some(&folder));
            }
            "moved from" => unsynced_moves.retain(|file| *file != folder),
            "moved to" => {
                let lost = unsynced_entries
                    .iter()
                    .find(|made| folder.starts_with(made));
                assert_eq!(
                    lost, None,
                    "{case}: a file moved into a folder that can vanish"
                );
                unsynced_moves.push(folder);
            }
            "settled" => assert_eq!(unsynced_moves, Vec::<PathBuf>::new(), "{case}"),
            other => panic!("{case}: {other}"),
        }
    }
}

#[test]
fn every_folder_reaches_the_disk_before_a_file_moves_into_it_and_every_move_before_the_flag_goes() {
    type Case = (&'static Earlier, fn() -> tempfile::TempDir);
    let cases: [Case; 2] = [
        (&LINUX, || three_documents().0),
        (&WINDOWS, || windows_profile().0),
    ];
    for (earlier, profile) in cases {
        let start = || {
            let data = fresh_nightly_start();
            if !earlier.sealed.is_empty() {
                std::fs::create_dir(data.path().join("Sync")).unwrap();
                std::fs::write(data.path().join("Sync/sync-key-x64.dpapi"), "older key").unwrap();
            }
            data
        };
        super::moves::STEPS.take();
        let data = start();
        import_with(earlier, profile().path(), data.path(), 30, &|_| Ok(())).unwrap();
        assert_a_power_loss_never_loses_a_moved_file(&format!("{} import", earlier.app));
        let mut undone = 0;
        for stop in 1..12 {
            let (root, data) = (profile(), start());
            let fail = |at: usize| match at == stop {
                true => Err(std::io::Error::other("the disk filled")),
                false => Ok(()),
            };
            let result = import_with(earlier, root.path(), data.path(), 31, &fail);
            undone += usize::from(result.is_err());
            assert_a_power_loss_never_loses_a_moved_file(&format!("{} undo {stop}", earlier.app));
            let data = start();
            if crashes(earlier, root.path(), data.path(), stop) {
                super::moves::STEPS.take();
                if let Some(done) = resume(earlier, data.path(), &|_| Ok(())) {
                    let case = format!("{} resume {stop}", earlier.app);
                    assert!(done.is_ok(), "{case}: {done:?}");
                    assert_a_power_loss_never_loses_a_moved_file(&case);
                }
            }
        }
        assert!(undone > 4, "only {undone} imports were undone");
    }
}

#[cfg(unix)]
#[test]
fn a_data_folder_that_is_a_link_imports_finishes_and_undoes_like_any_other() {
    type Case = (&'static Earlier, fn() -> tempfile::TempDir);
    let cases: [Case; 2] = [
        (&LINUX, || three_documents().0),
        (&WINDOWS, || windows_profile().0),
    ];
    for (earlier, profile) in cases {
        let linked = || {
            let (real, around) = (fresh_nightly_start(), tempfile::tempdir().unwrap());
            let link = around.path().join("data");
            std::os::unix::fs::symlink(real.path(), &link).unwrap();
            (real, around, link)
        };
        let before = documents(fresh_nightly_start().path());
        let (_real, _around, link) = linked();
        let done = import_with(earlier, profile().path(), &link, 30, &|_| Ok(()));
        assert!(matches!(done, Ok(Imported::Done { .. })), "{done:?}");
        let after = documents(&link);
        for stop in 1..=MARKER_STEP {
            let (_real, _around, link) = linked();
            assert!(crashes(earlier, profile().path(), &link, stop));
            let done = resume(earlier, &link, &|_| Ok(()));
            assert!(
                matches!(done, Some(Ok(Imported::Done { .. }))),
                "stop {stop}: {done:?}"
            );
            assert_eq!(documents(&link), after, "stop {stop}");
            let (_real, _around, link) = linked();
            let fail = |at: usize| match at == stop {
                true => Err(std::io::Error::other("the disk filled")),
                false => Ok(()),
            };
            let undone = import_with(earlier, profile().path(), &link, 31, &fail);
            assert!(
                matches!(undone, Err(Failure::Untouched(_))),
                "{stop}: {undone:?}"
            );
            assert_eq!(documents(&link), before, "stop {stop}");
            assert!(!link.join(earlier.moving).exists(), "stop {stop}");
        }
    }
}

#[cfg(unix)]
#[test]
fn originals_that_cannot_be_reached_right_now_keep_the_flag_until_they_are_back() {
    use std::os::unix::fs::PermissionsExt;
    for loses_a_copy in [true, false] {
        for folder in [crate::adopt::BACKUPS_DIR, "aside", STAGING_DIR] {
            let (engine, current) = three_documents();
            let data = fresh_nightly_start();
            let before = documents(data.path());
            assert!(crashes(
                &LINUX,
                engine.path(),
                data.path(),
                FIRST_MOVE_IN + 1
            ));
            if loses_a_copy {
                let copy = data.path().join(STAGING_DIR).join("sync-state.nns");
                std::fs::remove_file(copy).unwrap();
            }
            let closed = match folder {
                "aside" => set_aside(data.path(), 31),
                name => data.path().join(name),
            };
            let mode =
                |bits| std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(bits));
            mode(0o000).unwrap();
            let unreachable = std::fs::symlink_metadata(closed.join("any"))
                .is_err_and(|problem| problem.kind() == std::io::ErrorKind::PermissionDenied);
            let refused = unreachable.then(|| import_for_start(&without_a_profile(data.path())));
            mode(0o700).unwrap();
            let case = format!("{folder}, loses a copy: {loses_a_copy}");
            if let Some(refused) = refused {
                assert!(refused.is_err(), "{case}");
                assert!(data.path().join(MOVING_FILE).is_file(), "{case}");
            }
            import_for_start(&without_a_profile(data.path())).unwrap();
            if loses_a_copy {
                assert_eq!(documents(data.path()), before, "{case}");
            } else {
                assert_eq!(read(data.path(), SESSION), current, "{case}");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn a_flag_that_cannot_be_read_right_now_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let (engine, current) = three_documents();
    let data = fresh_nightly_start();
    assert!(crashes(&LINUX, engine.path(), data.path(), FIRST_MOVE_IN));
    let before = snapshot(data.path());
    let flag = data.path().join(MOVING_FILE);
    let mode = |bits| std::fs::set_permissions(&flag, std::fs::Permissions::from_mode(bits));
    mode(0o000).unwrap();
    let unreadable = std::fs::File::open(&flag).is_err();
    let refused = unreadable.then(|| import(engine.path(), data.path(), 36));
    mode(0o600).unwrap();
    if let Some(refused) = refused {
        assert!(matches!(refused, Err(Failure::Unfinished(_))));
        assert_eq!(snapshot(data.path()), before);
    }
    import(engine.path(), data.path(), 36).unwrap();
    assert_eq!(read(data.path(), SESSION), current);
    let aside = set_aside(data.path(), 31);
    assert_eq!(read(&aside, SESSION), "fresh session");
}

#[test]
fn an_unusable_backups_folder_never_keeps_an_unchanged_profile_from_opening() {
    for (earlier, root) in [
        (&LINUX, three_documents().0),
        (&WINDOWS, windows_profile().0),
    ] {
        let data = fresh_nightly_start();
        std::fs::write(data.path().join(crate::adopt::BACKUPS_DIR), "not a folder").unwrap();
        let before = snapshot(data.path());
        for stamp in [40, 41] {
            let refused = import_with(earlier, root.path(), data.path(), stamp, &|_| Ok(()));
            assert!(matches!(refused, Err(Failure::Untouched(_))), "{refused:?}");
            assert_eq!(snapshot(data.path()), before, "{}", earlier.app);
        }
    }
}

#[test]
fn a_flag_never_moves_a_file_that_isnt_an_importable_document() {
    for name in [
        "../outside",
        "ardia.lock",
        "Sync/../../outside",
        "linux-session.json",
    ] {
        let around = tempfile::tempdir().unwrap();
        let data = around.path().join("data");
        std::fs::create_dir_all(data.join(STAGING_DIR)).unwrap();
        std::fs::create_dir(data.join("Sync")).unwrap();
        std::fs::write(around.path().join("outside"), "not a document").unwrap();
        for own in ["ardia.lock", "linux-session.json"] {
            std::fs::write(data.join(own), "not a document").unwrap();
        }
        assert!(data.join(name).is_file(), "{name}");
        let flag = serde_json::json!({
            "stamp": 1, "files": [SESSION, name], "inTheWay": [], "undoable": true
        });
        std::fs::write(data.join(STAGING_DIR).join(SESSION), session(Some(11))).unwrap();
        std::fs::write(data.join(MOVING_FILE), flag.to_string()).unwrap();
        let before = snapshot(around.path());
        assert!(resume(&LINUX, &data, &|_| Ok(())).is_none(), "{name}");
        assert_eq!(snapshot(around.path()), before, "{name}");
    }
}

#[test]
fn a_flag_that_names_no_usable_documents_still_stops_the_start_without_the_earlier_folder() {
    for flag in [
        String::new(),
        r#"{"stamp":1,"files":["session.json","../outside"],"inTheWay":[],"undoable":true}"#
            .to_owned(),
        r#"{"stamp":1,"files":[],"inTheWay":[],"undoable":true}"#.to_owned(),
        r#"{"stamp":1,"files":["onboarding.json"],"inTheWay":[],"undoable":true}"#.to_owned(),
    ] {
        let data = tempfile::tempdir().unwrap();
        std::fs::write(data.path().join(MOVING_FILE), &flag).unwrap();
        std::fs::create_dir(data.path().join(STAGING_DIR)).unwrap();
        std::fs::write(data.path().join("onboarding.json"), "half").unwrap();
        assert!(import_for_start(&without_a_profile(data.path())).is_err());
        let (engine, current) = three_documents();
        let done = import(engine.path(), data.path(), 34).unwrap();
        assert!(matches!(done, Imported::Done { files: 3, .. }), "{flag}");
        assert_eq!(read(data.path(), SESSION), current);
    }
}

#[test]
fn a_marker_path_that_isnt_a_plain_file_leaves_the_profile_untouched() {
    let (engine, _) = three_documents();
    let data = fresh_nightly_start();
    std::fs::create_dir(data.path().join(MARKER_FILE)).unwrap();
    let before = snapshot(data.path());
    assert!(matches!(
        import(engine.path(), data.path(), 3),
        Err(Failure::Untouched(_))
    ));
    assert!(!data.path().join(MOVING_FILE).exists());
    assert_eq!(snapshot(data.path()), before);
}

#[test]
fn a_staging_folder_a_crash_left_is_cleared_and_the_import_goes_on() {
    let (engine, current) = three_documents();
    let data = tempfile::tempdir().unwrap();
    let stale = data.path().join(STAGING_DIR);
    std::fs::create_dir(&stale).unwrap();
    std::fs::write(stale.join(SESSION), "half").unwrap();
    assert!(matches!(
        import(engine.path(), data.path(), 2).unwrap(),
        Imported::Done { files: 3, .. }
    ));
    assert!(!stale.exists());
    assert_eq!(read(data.path(), SESSION), current);
}

#[test]
fn only_a_valid_import_marker_counts_as_adopted_on_the_next_start() {
    let (engine, _) = three_documents();
    let data = tempfile::tempdir().unwrap();
    import(engine.path(), data.path(), 144).unwrap();
    assert_eq!(
        crate::adopt::decide(data.path(), true),
        crate::adopt::Prepared::AlreadyAdopted
    );
    let marker = data.path().join(MARKER_FILE);
    for (stamp, unreadable) in [(145, "not json"), (146, r#"{"version":1}"#)] {
        std::fs::write(&marker, unreadable).unwrap();
        assert!(
            matches!(
                crate::adopt::decide(data.path(), true),
                crate::adopt::Prepared::Needed(_)
            ),
            "{unreadable}"
        );
        std::fs::write(data.path().join(MOVING_FILE), "").unwrap();
        assert!(
            matches!(
                import(engine.path(), data.path(), stamp),
                Ok(Imported::Done { files: 3, .. })
            ),
            "{unreadable}"
        );
        assert!(has_valid_marker(data.path()));
        assert!(!data.path().join(MOVING_FILE).exists());
    }
    std::fs::remove_file(&marker).unwrap();
    std::fs::create_dir(&marker).unwrap();
    assert!(matches!(
        crate::adopt::decide(data.path(), true),
        crate::adopt::Prepared::Needed(_)
    ));
}

fn windows_profile() -> (tempfile::TempDir, String) {
    let earlier = tempfile::tempdir().unwrap();
    let current = session(Some(11));
    for (name, body) in [
        ("session.json", current.as_str()),
        ("bookmarks-cache.json", r#"{"trees":{}}"#),
        ("sync.json", r#"{"device":"d"}"#),
        ("window-placement.txt", "0 0 1024 720 0"),
        ("linux-session.json", "{}"),
        ("rnw-migration.json", "{}"),
        ("Sync/sync-key-x64.dpapi", "sealed key"),
        ("Sync/notes.txt", "not a key"),
        ("Secrets/account-x61.dpapi", "sealed account"),
    ] {
        let path = earlier.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    (earlier, current)
}

const FROM_WINDOWS: [&str; 5] = [
    "session.json",
    "bookmarks-cache.json",
    "sync.json",
    "Sync/sync-key-x64.dpapi",
    "Secrets/account-x61.dpapi",
];

#[test]
fn the_earlier_windows_app_gives_its_documents_and_sealed_keys() {
    let (earlier, current) = windows_profile();
    let before = snapshot(earlier.path());
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir(data.path().join("Sync")).unwrap();
    std::fs::write(data.path().join("Sync/sync-key-x64.dpapi"), "older key").unwrap();
    std::fs::write(data.path().join("session.json"), "older session").unwrap();
    let done = import_with(&WINDOWS, earlier.path(), data.path(), 7, &|_| Ok(())).unwrap();
    let Imported::Done {
        files: 5,
        kept_aside: Some(aside),
    } = done
    else {
        panic!("{done:?}");
    };
    assert_eq!(read(data.path(), SESSION), current);
    for name in &FROM_WINDOWS[1..] {
        assert_eq!(
            read(data.path(), name),
            read(earlier.path(), name),
            "{name}"
        );
    }
    assert_eq!(read(&aside, "Sync/sync-key-x64.dpapi"), "older key");
    assert_eq!(read(&aside, SESSION), "older session");
    for left in [
        "window-placement.txt",
        "linux-session.json",
        "rnw-migration.json",
        "Sync/notes.txt",
    ] {
        assert!(!data.path().join(left).exists(), "{left} was carried");
    }
    assert!(WINDOWS.has_valid_marker(data.path()) && !LINUX.has_valid_marker(data.path()));
    assert_eq!(
        snapshot(earlier.path()),
        before,
        "the earlier folder stays as it was"
    );
}

#[test]
fn a_stop_at_any_step_of_the_windows_import_is_finished_by_the_next_start() {
    let mut stops = 0;
    for at in 1.. {
        let (earlier, current) = windows_profile();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(data.path().join("session.json"), "older session").unwrap();
        let stop = |step| match step == at {
            true => Err(std::io::Error::other("stopped")),
            false => Ok(()),
        };
        let stopped = import_with(&WINDOWS, earlier.path(), data.path(), 7, &stop).is_err();
        stops += usize::from(stopped);
        let finished = import_with(&WINDOWS, earlier.path(), data.path(), 8, &|_| Ok(()));
        assert!(finished.is_ok(), "stop {at}: {finished:?}");
        assert_eq!(read(data.path(), SESSION), current, "stop {at}");
        for name in &FROM_WINDOWS[1..] {
            assert_eq!(
                read(data.path(), name),
                read(earlier.path(), name),
                "stop {at}: {name}"
            );
        }
        let older = [7, 8].iter().any(|stamp| {
            let aside = data
                .path()
                .join(format!("Backups/{}{stamp}", WINDOWS.kept_aside));
            std::fs::read_to_string(aside.join(SESSION)).is_ok_and(|text| text == "older session")
        });
        assert!(older, "stop {at}: the older session is kept aside");
        if !stopped {
            break;
        }
    }
    assert!(stops >= 6, "only {stops} steps were stopped");
}

#[cfg(unix)]
#[test]
fn a_linked_sealed_folder_in_the_app_is_refused_before_anything_moves() {
    for folder in WINDOWS.sealed {
        let (earlier, _) = windows_profile();
        let (data, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for name in ["sync-key-x64.dpapi", "account-x61.dpapi"] {
            std::fs::write(outside.path().join(name), "not Ardia's").unwrap();
        }
        std::os::unix::fs::symlink(outside.path(), data.path().join(folder)).unwrap();
        std::fs::write(data.path().join(SESSION), "older session").unwrap();
        let before = (snapshot(outside.path()), snapshot(data.path()));
        let refused = import_with(&WINDOWS, earlier.path(), data.path(), 7, &|_| Ok(()));
        assert!(
            matches!(refused, Err(Failure::Untouched(_))),
            "{folder}: {refused:?}"
        );
        assert_eq!(
            (snapshot(outside.path()), snapshot(data.path())),
            before,
            "{folder}"
        );
    }
}

mod undone_after_harm;
