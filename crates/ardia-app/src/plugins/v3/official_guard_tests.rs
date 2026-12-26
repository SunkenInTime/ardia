use std::collections::BTreeSet;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ardia_ui::host::{LinkedProgram, OfficialPlugin, OfficialPluginState};
use ardia_ui::plugins::disclosure::AccessToggle;

use super::grants::GrantBook;
use super::manager::{Manager, ManagerConfig};
use super::manifest::parse;
use super::migrate::{self, Migration};
use super::official::tests::{Served, approve_v2, archive, entry, install_v2, record_v2, saved};
use super::official::{NOT_IN_CATALOG, TAMPERED_OFFICIAL, read_receipts};
use super::programs::{LinkState, UNREVIEWED, v3_places};
use super::programs_tests::{
    Bench, bench, enable, launcher, programs_manifest, tool, write_plugin,
};
use super::safe_mode::SafeModeReason;
use super::settings_route::Route;
use super::test_support::{NoBrowser, Quiet};
use crate::plugins::official::CANCELLED;
use crate::plugins::programs::tests::{program_file, write_script};
use crate::plugins::programs::{self, Bin, Places, owned_launchers, remove_still_held};

#[test]
fn relinking_after_plugin_json_changes_stages_nothing_unreviewed() {
    let bench = bench();
    let dir = bench.data.join("Plugins").join("tool");
    write_plugin(
        &dir,
        &programs_manifest("tool", "1.0.0", &tool("tool"), ""),
        &["tool"],
    );
    enable(&bench.manager, "tool");
    let store = bench.scratch.root.join("ProgramsV3").join("tool");
    let listed = |path: &Path| -> BTreeSet<String> {
        std::fs::read_dir(path)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .collect()
    };
    let before = listed(&store);
    let grown = format!("{},{}", tool("tool"), tool("extra"));
    write_plugin(
        &dir,
        &programs_manifest("tool", "1.0.0", &grown, ""),
        &["tool", "extra"],
    );
    assert_eq!(
        bench.manager.programs().relink("tool"),
        Ok(LinkState::Failed(UNREVIEWED.into()))
    );
    assert_eq!(listed(&store), before, "nothing new was staged");
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "extra")).is_err());
}

#[test]
fn a_tampered_official_copy_never_starts() {
    let bench = bench();
    let good = archive("1.0.0", "");
    bench.manager.set_official_catalog(vec![entry(&good, None)]);
    bench
        .manager
        .install_official_archive("cli", &saved(&bench, &good))
        .unwrap();
    bench
        .manager
        .set_grant("cli", AccessToggle::Enabled, true)
        .unwrap();
    let runtime = bench.manager.official_root().join("cli/bin/ardia");
    std::fs::write(&runtime, "#!/bin/sh\necho tampered\n").unwrap();
    assert_eq!(
        bench.manager.enable("cli"),
        Err(TAMPERED_OFFICIAL.to_owned())
    );
    assert!(!bench.manager.is_running("cli"));
    approve_v2(&bench);
    bench.manager.disable("cli");
    assert!(matches!(
        bench.manager.migrate_official_v2("cli").unwrap(),
        Migration::NeedsReview(_)
    ));
    assert!(!bench.manager.is_running("cli"));
}

#[test]
fn migration_writes_one_grant_with_every_opt_in_off() {
    let text = r#"{"manifest":3,"id":"cli","name":"Command Line","version":"1.0.0","official":true,"main":"main.js","capabilities":{"uiOverrides":true,"process":true}}"#;
    let manifest = parse(text).unwrap();
    let mut book = GrantBook::in_memory();
    assert_eq!(
        migrate::carry_over(
            &mut book,
            &manifest,
            true,
            migrate::LegacyApproval::Approved
        ),
        Ok(Migration::Migrated)
    );
    let grants = book.get("cli").unwrap().clone();
    assert!(grants.is_enabled());
    assert_eq!(grants.approved, manifest.capability_hash());
    assert!(
        grants.has(super::grants::Grant::UiOverrides)
            && grants.has(super::grants::Grant::Subprocesses)
            && grants.has(super::grants::Grant::PrivateWindows)
    );
    assert!(
        grants.has(super::grants::Grant::WindowRoot)
            && grants.has(super::grants::Grant::TabViewport)
            && grants.has(super::grants::Grant::WebViewOrigins)
    );
    let data = crate::test_folders::tempdir().unwrap();
    let mut failing = GrantBook::load(data.path());
    let folder = data.path().join(super::grants::GRANTS_FOLDER);
    let _refused = ardia_fs::durable::refuse_writes_to(&folder.join(super::grants::GRANTS_FILE));
    assert!(
        migrate::carry_over(
            &mut failing,
            &manifest,
            true,
            migrate::LegacyApproval::Approved,
        )
        .is_err()
    );
    assert!(failing.get("cli").is_none(), "nothing half-written stays");
}

#[test]
fn a_forged_v2_record_never_approves_a_v3_copy() {
    let bench = bench();
    let good = archive("1.0.0", "");
    bench.manager.set_official_catalog(vec![entry(&good, None)]);
    bench
        .manager
        .install_official_archive("cli", &saved(&bench, &good))
        .unwrap();
    record_v2(&bench.data, &"a".repeat(64));
    assert_eq!(
        bench.manager.migrate_official_v2("cli").unwrap(),
        Migration::NotApproved
    );
    let real = install_v2(&bench);
    record_v2(&bench.data, &"b".repeat(64));
    assert_eq!(
        bench.manager.migrate_official_v2("cli").unwrap(),
        Migration::NotApproved
    );
    record_v2(&bench.data, &real);
    assert_eq!(
        bench.manager.migrate_official_v2("cli").unwrap(),
        Migration::Migrated
    );
}

fn manager_at(bench: &Bench) -> Arc<Manager> {
    let manager = Manager::new(
        ManagerConfig::isolated(&bench.data, &bench.config, true),
        Arc::new(NoBrowser),
        Arc::new(Quiet),
    );
    manager.set_program_places(Ok(v3_places(bench.scratch.places.clone())));
    manager
}

#[test]
fn a_removal_that_cannot_forget_the_approval_says_so_instead_of_calling_it_clean() {
    let bench = bench();
    let good = archive("1.0.0", "");
    let manager = manager_at(&bench);
    manager.set_official_catalog(vec![entry(&good, None)]);
    manager
        .install_official_archive("cli", &saved(&bench, &good))
        .unwrap();
    manager
        .set_grant("cli", AccessToggle::Enabled, true)
        .unwrap();
    let identity = manager.removal_identity("cli").unwrap();
    let grants = bench
        .data
        .join(super::grants::GRANTS_FOLDER)
        .join(super::grants::GRANTS_FILE);
    std::fs::remove_file(&grants).unwrap();
    crate::test_folders::create_dir_all(grants.join("blocked")).unwrap();

    let removal = manager.remove_confirmed_official("cli", &identity);

    assert!(removal.removed, "{removal:?}");
    let said = removal.reason.unwrap_or_default();
    assert!(said.contains("approval couldn't be cleared"), "{said:?}");
    manager.shutdown();
}

#[test]
fn startup_withdraws_commands_of_plugins_removed_or_changed_while_closed() {
    let bench = bench();
    let first = manager_at(&bench);
    for id in ["keep", "gone", "grown"] {
        let dir = bench.data.join("Plugins").join(id);
        write_plugin(&dir, &programs_manifest(id, "1.0.0", &tool(id), ""), &[id]);
        enable(&first, id);
        assert!(std::fs::symlink_metadata(launcher(&bench.scratch, id)).is_ok());
    }
    first.shutdown();
    drop(first);
    let gone = bench.data.join("Plugins").join("gone");
    std::fs::remove_dir_all(&gone).unwrap();
    let broken = bench.data.join("Plugins").join("grown");
    std::fs::write(
        broken.join("plugin.json"),
        r#"{"manifest":3,"id":"grown","name":"","main":"main.js"}"#,
    )
    .unwrap();
    let second = manager_at(&bench);
    second.start();
    second.shutdown();
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "keep")).is_ok());
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "gone")).is_err());
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "grown")).is_err());
    let store = bench.scratch.root.join("ProgramsV3");
    assert!(
        !store.join("gone").exists(),
        "an uninstalled copy is removed"
    );
}

fn legacy_launcher(places: &Places, plugin: &str, name: &str) -> PathBuf {
    places
        .store
        .join(plugin)
        .join(programs::CURRENT)
        .join("bin")
        .join(program_file(name))
}

#[test]
fn legacy_cleanup_never_removes_a_launcher_v3_took_over() {
    let bench = bench();
    let legacy = bench.scratch.places.clone();
    let current = v3_places(legacy.clone());
    assert_eq!(
        programs::bin_lock_path(&legacy),
        programs::bin_lock_path(&current),
        "both stores share one lock for the PATH folder"
    );
    let held = programs::bin_lock(&legacy).unwrap();
    let other = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(programs::bin_lock_path(&current).unwrap())
        .unwrap();
    assert!(matches!(
        other.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(held);
    let old = legacy_launcher(&legacy, "cli", "ardia");
    let new = legacy_launcher(&current, "cli", "ardia");
    for target in [&old, &new] {
        crate::test_folders::create_dir_all(target.parent().unwrap()).unwrap();
        write_script(target, "ardia");
    }
    crate::test_folders::create_dir_all(&legacy.bin_dir).unwrap();
    let entry = launcher(&bench.scratch, "ardia");
    symlink(&old, &entry).unwrap();
    let Ok(bin) = Bin::open(&legacy, false) else {
        panic!("the PATH folder didn't open");
    };
    let inspected = owned_launchers("cli", &BTreeSet::new(), &legacy, &bin);
    assert_eq!(inspected.len(), 1);
    std::fs::remove_file(&entry).unwrap();
    symlink(&new, &entry).unwrap();
    remove_still_held(&bin, &inspected);
    assert_eq!(
        std::fs::read_link(&entry).unwrap(),
        new,
        "v3's launcher stays"
    );
    programs::withdraw("cli", &legacy, false);
    assert_eq!(std::fs::read_link(&entry).unwrap(), new);
}

fn shown(name: &str) -> OfficialPlugin {
    OfficialPlugin {
        name: name.into(),
        title: name.into(),
        blurb: String::new(),
        icon: String::new(),
        state: OfficialPluginState::Available,
        version: None,
        update: None,
        example: None,
    }
}

#[test]
fn the_catalog_dispatch_installs_migrates_and_updates_a_manifest_3_package() {
    let bench = bench();
    let first = archive("1.0.0", "");
    let mut legacy_only = entry(&first, None);
    legacy_only.v3 = false;
    bench.manager.set_official_catalog(vec![legacy_only]);
    assert!(!bench.manager.serves_official("cli"));
    assert_eq!(
        bench
            .manager
            .deliver_official("cli", &Served(first.clone())),
        Err(NOT_IN_CATALOG.to_owned())
    );
    bench
        .manager
        .set_official_catalog(vec![entry(&first, None)]);
    assert!(bench.manager.serves_official("cli"));
    approve_v2(&bench);
    let installed = bench
        .manager
        .deliver_official("cli", &Served(first))
        .unwrap()
        .unwrap();
    assert_eq!(installed.version, "1.0.0");
    assert!(bench.manager.is_running("cli"), "migrated and started");
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_ok());
    let second = archive("1.1.0", "");
    let mut moved = entry(&second, None);
    moved.version = "1.1.0".into();
    bench.manager.set_official_catalog(vec![moved]);
    let mut listed = vec![shown("cli"), shown("other")];
    bench.manager.show_officials(&mut listed);
    assert_eq!(listed[0].state, OfficialPluginState::Installed);
    assert_eq!(listed[0].update.as_deref(), Some("1.1.0"));
    assert_eq!(listed[1].state, OfficialPluginState::Available);
    let updated = bench
        .manager
        .deliver_official("cli", &Served(second))
        .unwrap()
        .unwrap();
    assert_eq!(updated.previous.as_deref(), Some("1.0.0"));
    assert!(bench.manager.is_running("cli"));
    assert_eq!(read_receipts(&bench.data)["cli"].version, "1.1.0");
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_ok());
}

fn install_cli(bench: &Bench) {
    let good = archive("1.0.0", "");
    bench.manager.set_official_catalog(vec![entry(&good, None)]);
    bench
        .manager
        .install_official_archive("cli", &saved(bench, &good))
        .unwrap();
    enable(&bench.manager, "cli");
}

fn removes_through_v3(route: &Route<'_>, bench: &Bench) {
    let detail = route.detail("cli").expect("a v3 detail");
    assert_eq!(detail.title, "Command Line");
    assert_eq!(detail.version.as_deref(), Some("1.0.0"));
    assert_eq!(detail.programs, vec!["ardia".to_owned()]);
    assert!(detail.official && detail.active);
    assert_eq!(
        route.linked_programs("cli"),
        vec![LinkedProgram {
            program: "ardia".into(),
            version: Some("1.0.0".into()),
        }]
    );
    let identity = route.removal_identity("cli").unwrap();
    assert!(identity.folder_id.starts_with("v3:"), "{identity:?}");
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_ok());
    let removal = route.remove("cli", &identity);
    assert!(removal.removed, "{removal:?}");
    assert!(!bench.manager.official_root().join("cli").exists());
    assert!(read_receipts(&bench.data).is_empty());
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_err());
}

#[test]
fn settings_detail_removal_and_path_status_reach_the_manager_that_owns_the_install() {
    let bench = bench();
    let route = Route {
        v3: Some(&bench.manager),
    };
    install_cli(&bench);
    removes_through_v3(&route, &bench);
    assert!(route.detail("cli").is_none());
    install_cli(&bench);
    removes_through_v3(&route, &bench);
}

fn installed_then_tampered(bench: &Bench) -> Vec<super::super::folders::PinEntry> {
    let first = manager_at(bench);
    let good = archive("1.0.0", "");
    first.set_official_catalog(vec![entry(&good, None)]);
    first
        .install_official_archive("cli", &saved(bench, &good))
        .unwrap();
    enable(&first, "cli");
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_ok());
    first.shutdown();
    let catalog = first.official_catalog();
    drop(first);
    let program = bench.config.join("plugins/cli/bin/ardia");
    std::fs::write(&program, "#!/bin/sh\necho tampered\n").unwrap();
    catalog
}

#[test]
fn a_copy_tampered_while_closed_loses_its_commands_at_start() {
    let bench = bench();
    let catalog = installed_then_tampered(&bench);
    let second = manager_at(&bench);
    second.set_official_catalog(catalog);
    second.start();
    assert!(!second.is_running("cli"));
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_err());
    second.shutdown();
}

#[test]
fn enabling_a_tampered_copy_withdraws_its_commands() {
    let bench = bench();
    let catalog = installed_then_tampered(&bench);
    let second = manager_at(&bench);
    second.set_official_catalog(catalog);
    second.discover();
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_ok());
    assert_eq!(second.enable("cli"), Err(TAMPERED_OFFICIAL.to_owned()));
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_err());
    second.shutdown();
}

#[test]
fn an_update_during_safe_mode_waits_without_withdrawing_commands() {
    let bench = bench();
    install_cli(&bench);
    assert!(bench.manager.enter_safe_mode(SafeModeReason::Inspector));
    let newer = archive("1.1.0", "");
    bench
        .manager
        .set_official_catalog(vec![entry(&newer, None)]);
    bench
        .manager
        .install_official_archive("cli", &saved(&bench, &newer))
        .unwrap();
    assert!(!bench.manager.is_running("cli"));
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_ok());
    assert_eq!(bench.manager.exit_safe_mode(), Ok(1));
    assert!(bench.manager.is_running("cli"));
    assert!(std::fs::symlink_metadata(launcher(&bench.scratch, "ardia")).is_ok());
    bench.manager.shutdown();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    ReadStarts,
    ReadEnds,
    Change,
    SafeMode,
}

const STEPS: [Step; 4] = [
    Step::ReadStarts,
    Step::ReadEnds,
    Step::Change,
    Step::SafeMode,
];

fn orders_from(taken: &[Step]) -> Vec<Vec<Step>> {
    if taken.len() == STEPS.len() {
        return vec![taken.to_vec()];
    }
    let next = STEPS.iter().filter(|step| {
        !taken.contains(step) && (**step != Step::ReadEnds || taken.contains(&Step::ReadStarts))
    });
    next.flat_map(|step| orders_from(&[taken, &[*step]].concat()))
        .collect()
}

fn wait_for(what: &str, order: &[Step], done: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !done() {
        assert!(started.elapsed().as_secs() < 20, "{what}: {order:?}");
        std::thread::yield_now();
    }
}

fn paused_in_this_order(order: &[Step], removes: bool) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    let bench = bench();
    install_cli(&bench);
    bench.manager.settle_shown();
    let newer = archive("1.1.0", "");
    let package = saved(&bench, &newer);
    let manager = &bench.manager;
    manager.set_official_catalog(vec![entry(&newer, None)]);
    let identity = manager.removal_identity("cli").unwrap();
    let folders = manager.folders();
    let (reading, changed) = (AtomicBool::new(false), AtomicBool::new(false));
    let before = folders.waited();
    std::thread::scope(|scope| {
        let (sender, ends) = std::sync::mpsc::channel::<()>();
        let (mut sender, mut ends) = (Some(sender), Some(ends));
        let mut read = None;
        for step in order {
            match step {
                Step::ReadStarts => {
                    read = sender.take();
                    let (ends, reading) = (ends.take().unwrap(), &reading);
                    scope.spawn(move || {
                        folders.read(|| {
                            reading.store(true, Ordering::Release);
                            let _ = ends.recv();
                        });
                    });
                    wait_for("the read never started", order, || {
                        reading.load(Ordering::Acquire)
                    });
                }
                Step::ReadEnds => drop(read.take()),
                Step::Change => {
                    scope.spawn(|| {
                        if removes {
                            let removal = manager.remove_confirmed_official("cli", &identity);
                            assert!(removal.removed, "{removal:?}");
                        } else {
                            manager.install_official_archive("cli", &package).unwrap();
                        }
                        changed.store(true, Ordering::Release);
                    });
                    wait_for("the change neither ended nor waited", order, || {
                        changed.load(Ordering::Acquire) || folders.waited() > before
                    });
                }
                Step::SafeMode => {
                    manager.request_safe_mode(Some(SafeModeReason::Inspector));
                    wait_for("Safe Mode waits for a folder read", order, || {
                        manager.safe_mode().is_some() && !manager.is_running("cli")
                    });
                }
            }
        }
        wait_for("the change was left waiting", order, || {
            changed.load(Ordering::Acquire)
        });
    });
    assert!(
        !manager.is_running("cli"),
        "it runs in Safe Mode: {order:?}"
    );
    let kept = read_receipts(&bench.data).remove("cli");
    let kept = kept.map(|receipt| receipt.version);
    assert_eq!(kept.as_deref(), (!removes).then_some("1.1.0"));
    let waited = folders.waited() > before;
    manager.shutdown();
    waited
}

#[test]
fn no_order_of_a_folder_read_and_an_update_or_a_removal_holds_up_safe_mode() {
    let orders = orders_from(&[]);
    assert_eq!(orders.len(), 12);
    for removes in [false, true] {
        let waited = orders
            .iter()
            .filter(|order| paused_in_this_order(order, removes));
        assert!(waited.count() >= 4, "too few orders made the change wait");
    }
}

#[test]
fn a_removal_cancels_an_update_that_waits_for_the_same_folder() {
    let bench = bench();
    install_cli(&bench);
    bench.manager.settle_shown();
    let newer = archive("1.1.0", "");
    let package = saved(&bench, &newer);
    let manager = &bench.manager;
    manager.set_official_catalog(vec![entry(&newer, None)]);
    let identity = manager.removal_identity("cli").unwrap();
    let mut outdated = identity.clone();
    outdated.folder_id.push('x');
    let folders = manager.folders();
    let waiting = |many: usize| {
        let started = std::time::Instant::now();
        while folders.waited() < many {
            assert!(started.elapsed().as_secs() < 20, "{many} never waited");
            std::thread::yield_now();
        }
    };
    let before = folders.waited();
    std::thread::scope(|scope| {
        let (update, refused, removal) = folders.read(|| {
            let update = scope.spawn(|| manager.install_official_archive("cli", &package));
            waiting(before + 1);
            let refused = scope.spawn(|| manager.remove_confirmed_official("cli", &outdated));
            waiting(before + 2);
            assert!(!manager.official_install_cancelled("cli"));
            let removal = scope.spawn(|| manager.remove_confirmed_official("cli", &identity));
            waiting(before + 3);
            assert!(manager.official_install_cancelled("cli"));
            (update, refused, removal)
        });
        assert_eq!(update.join().unwrap().unwrap_err(), CANCELLED);
        assert!(!refused.join().unwrap().removed);
        let removal = removal.join().unwrap();
        assert!(removal.removed, "{removal:?}");
    });
    assert!(read_receipts(&bench.data).is_empty());
    assert!(!manager.official_root().join("cli").exists());
    manager.shutdown();
}

#[test]
fn corrupted_receipts_refuse_install_instead_of_overwriting_existing_receipts() {
    let bench = bench();
    let receipts = super::official::receipts_path(&bench.data);
    crate::test_folders::create_dir_all(receipts.parent().unwrap()).unwrap();
    std::fs::write(&receipts, "{not json").unwrap();
    let good = archive("1.0.0", "");
    bench.manager.set_official_catalog(vec![entry(&good, None)]);
    let problem = bench
        .manager
        .install_official_archive("cli", &saved(&bench, &good))
        .unwrap_err();
    assert!(problem.contains("receipts"), "{problem}");
    assert_eq!(std::fs::read_to_string(&receipts).unwrap(), "{not json");
    assert!(!bench.manager.official_root().join("cli").exists());
}

#[test]
fn a_local_plugin_in_data_root_blocks_official_install_without_being_changed() {
    let bench = bench();
    let local = bench.data.join("Plugins").join("cli");
    crate::test_folders::create_dir_all(&local).unwrap();
    std::fs::write(
        local.join("plugin.json"),
        r#"{"manifest":3,"id":"cli","name":"Local CLI","version":"0.1.0","main":"main.js"}"#,
    )
    .unwrap();
    std::fs::write(local.join("main.js"), "export function activate() {}").unwrap();
    let good = archive("1.0.0", "");
    bench.manager.set_official_catalog(vec![entry(&good, None)]);
    let problem = bench
        .manager
        .install_official_archive("cli", &saved(&bench, &good))
        .unwrap_err();
    assert_eq!(problem, super::official::FOLDER_TAKEN);
    assert!(read_receipts(&bench.data).is_empty());
    assert!(!bench.manager.official_root().join("cli").exists());
    assert!(local.join("plugin.json").exists());
}

#[test]
fn settings_route_exposes_v3_programs_and_relinks_through_v3() {
    let bench = bench();
    let route = Route {
        v3: Some(&bench.manager),
    };
    install_cli(&bench);
    let listed = route.plugin_programs();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].plugin, "cli");
    assert_eq!(listed[0].programs, vec!["ardia".to_owned()]);
    let relinked = route.relink_programs("cli").unwrap();
    assert_eq!(futures::executor::block_on(relinked), Ok(Ok(())));
    bench.manager.shutdown();
}

#[test]
fn official_update_with_changed_manifest_relinks_instead_of_looping_on_unreviewed() {
    let bench = bench();
    let manager = manager_at(&bench);
    let route = Route { v3: Some(&manager) };
    let old = archive("0.9.0", "");
    manager.set_official_catalog(vec![entry(&old, None)]);
    manager
        .install_official_archive("cli", &saved(&bench, &old))
        .unwrap();
    enable(&manager, "cli");
    let updated = archive("0.11.0", r#","process":true"#);
    let mut moved = entry(&updated, None);
    moved.version = "0.11.0".into();
    manager.set_official_catalog(vec![moved]);
    let delivered = manager
        .deliver_official("cli", &Served(updated))
        .unwrap()
        .unwrap();
    assert_eq!(delivered.version, "0.11.0");
    assert!(manager.is_running("cli"));
    assert!(
        matches!(
            manager.programs().state("cli"),
            Some(LinkState::Linked { ref linked, ref version, .. })
                if linked == &["ardia"] && version.starts_with("0.11.0-")
        ),
        "unexpected state: {:?}",
        manager.programs().state("cli")
    );
    let listed = route.plugin_programs();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].can_relink(), "{:?}", listed[0]);
    let relinked = route.relink_programs("cli").unwrap();
    assert_eq!(futures::executor::block_on(relinked), Ok(Ok(())));
    assert!(matches!(
        manager.programs().state("cli"),
        Some(LinkState::Linked { ref version, .. }) if version.starts_with("0.11.0-")
    ));
    let expected_hash = parse(&super::official::tests::cli_manifest(
        "0.11.0",
        r#","process":true"#,
    ))
    .unwrap()
    .capability_hash();
    assert_eq!(
        GrantBook::load(&bench.data).get("cli").unwrap().approved,
        expected_hash
    );
    manager.shutdown();
}

#[test]
fn startup_heals_verified_official_plugin_with_stale_approved_hash() {
    let bench = bench();
    let first = manager_at(&bench);
    let updated = archive("0.11.0", r#","process":true"#);
    let mut moved = entry(&updated, None);
    moved.version = "0.11.0".into();
    first.set_official_catalog(vec![moved.clone()]);
    first
        .install_official_archive("cli", &saved(&bench, &updated))
        .unwrap();
    let old_manifest = parse(&super::official::tests::cli_manifest("0.9.0", "")).unwrap();
    let mut book = GrantBook::load(&bench.data);
    book.turn_on_with_access(&old_manifest).unwrap();
    first.shutdown();
    drop(first);

    let second = manager_at(&bench);
    second.set_official_catalog(vec![moved]);
    second.start();
    assert!(second.is_running("cli"));
    assert!(
        matches!(
            second.programs().state("cli"),
            Some(LinkState::Linked { ref linked, ref version, .. })
                if linked == &["ardia"] && version.starts_with("0.11.0-")
        ),
        "unexpected state: {:?}",
        second.programs().state("cli")
    );
    let expected_hash = parse(&super::official::tests::cli_manifest(
        "0.11.0",
        r#","process":true"#,
    ))
    .unwrap()
    .capability_hash();
    assert_eq!(
        GrantBook::load(&bench.data).get("cli").unwrap().approved,
        expected_hash
    );
    second.shutdown();
}

#[test]
fn removing_your_own_plugin_leaves_its_secrets_as_they_are() {
    let bench = bench();
    let secrets = crate::plugins::secrets::PluginSecrets::isolated(bench.data.clone());
    secrets.set("v3.mine", "token", "still here").unwrap();
    let dir = bench.data.join("Plugins").join("mine");
    write_plugin(
        &dir,
        &programs_manifest("mine", "1.0.0", &tool("mine"), ""),
        &["mine"],
    );
    enable(&bench.manager, "mine");
    let identity = bench.manager.user_removal_identity("mine").unwrap();

    let removal =
        futures::executor::block_on(bench.manager.remove_in_background("mine", &identity)).unwrap();

    assert!(removal.removed, "{removal:?}");
    assert!(removal.secrets.is_none());
    assert!(!dir.exists());
    assert_eq!(
        secrets.get("v3.mine", "token").unwrap().as_deref(),
        Some("still here")
    );
    bench.manager.shutdown();
}
