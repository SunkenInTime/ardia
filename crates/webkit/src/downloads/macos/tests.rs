use super::*;

#[test]
fn download_errors_use_only_known_domains_and_codes() {
    use DownloadFailureReason::*;
    for (errno, reason) in [
        (libc::EACCES, AccessDenied),
        (libc::ENOSPC, DiskFull),
        (libc::ENAMETOOLONG, PathTooLong),
        (libc::EFBIG, FileTooLarge),
    ] {
        assert_eq!(
            file_failure(&std::io::Error::from_raw_os_error(errno)),
            Some(reason)
        );
    }
    assert_eq!(
        failure_phase("NSPOSIXErrorDomain", libc::ENOSPC as isize),
        Phase::Failed(Some(DiskFull))
    );
    assert_eq!(
        failure_phase("NSCocoaErrorDomain", 513),
        Phase::Failed(Some(AccessDenied))
    );
    assert_eq!(
        failure_phase("NSURLErrorDomain", -1009),
        Phase::Failed(Some(Network))
    );
    assert_eq!(failure_phase("NSURLErrorDomain", -999), Phase::Cancelled);
    assert_eq!(failure_phase("other", -1009), Phase::Failed(None));
}

#[test]
fn background_progress_changes_coalesce_into_one_tick_and_rearm_after_each_tick() {
    use std::sync::Arc;
    use std::sync::mpsc;
    let latch = Arc::new(TickLatch::new());
    let (round, rounds) = mpsc::channel::<()>();
    let (dispatched, dispatches) = mpsc::channel::<usize>();
    let background = Arc::clone(&latch);
    let observer = std::thread::spawn(move || {
        for () in rounds {
            let queued = (0..5).filter(|_| background.arm()).count();
            if dispatched.send(queued).is_err() {
                return;
            }
        }
    });
    for _ in 0..3 {
        round.send(()).unwrap();
        assert_eq!(dispatches.recv().unwrap(), 1);
        latch.release();
    }
    drop(round);
    observer.join().unwrap();
}

#[test]
fn native_classes_match_their_protocols() {
    use objc2::ClassType as _;
    crate::platform::native_audit::assert_signatures(
        DownloadDelegate::class(),
        &[
            (
                "download:decideDestinationUsingResponse:suggestedFilename:completionHandler:",
                "v@:@@@@?",
            ),
            ("downloadDidFinish:", "v@:@"),
            ("download:didFailWithError:resumeData:", "v@:@@@"),
            (
                "observeValueForKeyPath:ofObject:change:context:",
                "v@:@@@^v",
            ),
        ],
    );
}

#[test]
fn a_download_destination_is_never_answered_off_the_main_thread_and_is_cancelled_at_quit() {
    use std::cell::RefCell;
    use std::rc::Rc;
    type Answered = Rc<RefCell<Vec<(Option<PathBuf>, bool)>>>;
    let got: Answered = Rc::new(RefCell::new(Vec::new()));
    let waiting = |got: &Answered| {
        let seen = Rc::clone(got);
        Destination {
            accept: Box::new(move |target, replacing| seen.borrow_mut().push((target, replacing))),
            fallback: PathBuf::from("/tmp"),
            name: "f.zip".into(),
        }
    };
    let id = park_destination(waiting(&got)).unwrap();
    give_destination(id, Some(PathBuf::from("/tmp/x")), true);
    assert!(
        got.borrow().is_empty(),
        "a test thread isn't the main thread, so the answer waits for it"
    );
    answer_waiting_destinations();
    assert_eq!(
        *got.borrow(),
        vec![(None, false)],
        "a waiting download is cancelled at quit"
    );
    finish_destination(id, Some(PathBuf::from("/tmp/late")), true);
    assert_eq!(
        got.borrow().len(),
        1,
        "a save panel answering after quit does nothing"
    );
    assert_eq!(park_destination(waiting(&got)), None);
    assert_eq!(
        got.borrow().last(),
        Some(&(None, false)),
        "a download asking after quit is cancelled at once"
    );
}

fn listing(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_file_put_in_the_target_after_the_check_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.txt");
    std::fs::write(&target, "old").unwrap();
    let chosen = identity(&target);
    let staged = dir.path().join("staged");
    std::fs::write(&staged, "download").unwrap();
    let swap_target = target.clone();
    let placed = place_checked(&staged, &target, chosen, move || {
        std::fs::remove_file(&swap_target).unwrap();
        std::fs::write(&swap_target, "saved meanwhile").unwrap();
    });
    assert_eq!(placed, Some(dir.path().join("a (1).txt")));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "saved meanwhile");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("a (1).txt")).unwrap(),
        "download"
    );
    assert!(!staged.exists());
}

#[test]
fn replacing_a_download_leaves_only_the_download_behind() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Downloads");
    std::fs::create_dir_all(&folder).unwrap();
    let target = folder.join("a.txt");
    std::fs::write(&target, "old").unwrap();
    let chosen = identity(&target);
    let staging = folder.join(".ardia-download-s32");
    std::fs::create_dir_all(&staging).unwrap();
    let staged = staging.join("a.txt");
    std::fs::write(&staged, "download").unwrap();
    let placed = settle_staged(&staging, &staged, &target, chosen, || {});
    assert_eq!(placed.unwrap(), target);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "download");
    assert_eq!(listing(&folder), ["a.txt"]);
}

#[test]
fn a_file_saved_meanwhile_is_kept_beside_the_download_without_staging_leftovers() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Downloads");
    std::fs::create_dir_all(&folder).unwrap();
    let target = folder.join("a.txt");
    std::fs::write(&target, "old").unwrap();
    let chosen = identity(&target);
    let staging = folder.join(".ardia-download-s33");
    std::fs::create_dir_all(&staging).unwrap();
    let staged = staging.join("a.txt");
    std::fs::write(&staged, "download").unwrap();
    let swap_target = target.clone();
    let placed = settle_staged(&staging, &staged, &target, chosen, move || {
        std::fs::remove_file(&swap_target).unwrap();
        std::fs::write(&swap_target, "saved meanwhile").unwrap();
    });
    assert_eq!(placed.unwrap(), folder.join("a (1).txt"));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "saved meanwhile");
    assert_eq!(
        std::fs::read_to_string(folder.join("a (1).txt")).unwrap(),
        "download"
    );
    assert_eq!(listing(&folder), ["a (1).txt", "a.txt"]);
}

#[test]
fn a_symlink_put_in_the_target_is_never_replaced_or_followed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Downloads");
    std::fs::create_dir_all(&folder).unwrap();
    let elsewhere = dir.path().join("elsewhere.txt");
    std::fs::write(&elsewhere, "unrelated").unwrap();
    let target = folder.join("a.txt");
    std::fs::write(&target, "old").unwrap();
    let chosen = identity(&target);
    let staged = folder.join("staged");
    std::fs::write(&staged, "download").unwrap();
    let swap_target = target.clone();
    let link_to = elsewhere.clone();
    let placed = place_checked(&staged, &target, chosen, move || {
        std::fs::remove_file(&swap_target).unwrap();
        std::os::unix::fs::symlink(&link_to, &swap_target).unwrap();
    });
    assert_eq!(placed, Some(folder.join("a (1).txt")));
    assert!(
        std::fs::symlink_metadata(&target)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(std::fs::read_link(&target).unwrap(), elsewhere);
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "unrelated");
    assert_eq!(
        std::fs::read_to_string(folder.join("a (1).txt")).unwrap(),
        "download"
    );
}

#[test]
fn readers_never_find_a_download_missing_while_it_is_replaced() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    struct StopOnDrop<'a>(&'a AtomicBool);
    impl Drop for StopOnDrop<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.txt");
    std::fs::write(&target, "0").unwrap();
    let replacing = AtomicBool::new(true);
    let missing = AtomicUsize::new(0);
    let looked = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let stop_readers = StopOnDrop(&replacing);
        let readers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    while replacing.load(Ordering::Acquire) {
                        match std::fs::symlink_metadata(&target) {
                            Ok(_) => {}
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                                missing.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(error) => panic!("reading the download failed: {error}"),
                        }
                        looked.fetch_add(1, Ordering::Relaxed);
                    }
                })
            })
            .collect();
        for round in 0..16384 {
            let staged = dir.path().join(format!("staged-{round}"));
            std::fs::write(&staged, round.to_string()).unwrap();
            assert_eq!(
                place(&staged, &target, identity(&target)),
                Some(target.clone())
            );
        }
        drop(stop_readers);
        for reader in readers {
            reader.join().unwrap();
        }
    });
    assert!(looked.into_inner() > 0);
    assert_eq!(
        missing.into_inner(),
        0,
        "a reader found the download missing while it was replaced"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "16383");
    assert_eq!(listing(dir.path()), ["a.txt"]);
}

#[test]
fn a_confirmed_replace_overwrites_the_chosen_file() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.txt");
    std::fs::write(&target, "old").unwrap();
    let chosen = identity(&target);
    assert!(chosen.is_some());
    let staged = dir.path().join("staged");
    std::fs::write(&staged, "new").unwrap();
    assert_eq!(place(&staged, &target, chosen), Some(target.clone()));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
    assert!(!dir.path().join("a (1).txt").exists());

    let again = dir.path().join("again");
    std::fs::write(&again, "newer").unwrap();
    std::fs::remove_file(&target).unwrap();
    std::fs::write(&target, "someone else's").unwrap();
    let other = dir.path().join("other");
    std::fs::write(&other, "x").unwrap();
    let swapped = identity(&other);
    assert_eq!(
        place(&again, &target, swapped),
        Some(dir.path().join("a (1).txt"))
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "someone else's");
    assert_eq!(
        place(&other, &target, None),
        Some(dir.path().join("a (2).txt"))
    );
}

fn without_disk_notes(folder: &Path) -> Vec<String> {
    let mut names = listing(folder);
    names.retain(|name| !name.starts_with("._"));
    names
}

fn a_name_is_claimed_only_while_free(folder: &Path) {
    let file = folder.join("staged");
    let target = folder.join("a.txt");
    let staged = || std::fs::write(&file, "download").unwrap();
    let refused = |because: Moved, theirs: &str, before_move: &dyn Fn()| {
        staged();
        let moved = claim_name_and_move(&file, &target, before_move, still_claimed);
        assert_eq!(moved.unwrap(), because);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "download");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), theirs);
        std::fs::remove_file(&target).unwrap();
    };
    let swapped_for = |theirs: &str| {
        std::fs::remove_file(&target).unwrap();
        std::fs::write(&target, theirs).unwrap();
    };
    std::fs::write(&target, "another file").unwrap();
    refused(Moved::NameTaken, "another file", &|| {});
    refused(Moved::ClaimLost, "another file", &|| {
        std::fs::write(&target, "another file").unwrap()
    });
    refused(Moved::ClaimLost, "another file", &|| {
        swapped_for("another file")
    });
    refused(Moved::ClaimLost, "", &|| swapped_for(""));
    refused(Moved::ClaimLost, "another file", &|| {
        std::fs::write(folder.join("b.txt"), "another file").unwrap();
        std::fs::rename(folder.join("b.txt"), &target).unwrap();
    });

    std::fs::remove_file(&file).unwrap();
    let missing = claim_name_and_move(&file, &target, || {}, still_claimed).unwrap_err();
    assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
    assert!(
        without_disk_notes(folder).is_empty(),
        "no empty file stays behind"
    );

    staged();
    let moved = claim_name_and_move(&file, &target, || {}, still_claimed);
    assert_eq!(moved.unwrap(), Moved::Landed);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "download");
    assert_eq!(without_disk_notes(folder), ["a.txt"]);
    std::fs::remove_file(&target).unwrap();
}

fn one_swapped_name_leads_to_the_next(folder: &Path) {
    let file = folder.join("staged");
    let target = folder.join("a.txt");
    std::fs::write(&file, "download").unwrap();
    let mut swaps = 0;
    let placed = place_with(&file, &target, |file, name| {
        let swap = || {
            swaps += 1;
            if swaps == 1 {
                std::fs::remove_file(name).unwrap();
                std::fs::write(name, "another file").unwrap();
            }
        };
        claim_name_and_move(file, name, swap, still_claimed)
    });
    assert_eq!(placed.unwrap(), folder.join("a (1).txt"));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "another file");
    assert_eq!(
        std::fs::read_to_string(folder.join("a (1).txt")).unwrap(),
        "download"
    );
}

#[test]
fn a_disk_that_never_knows_its_own_file_is_left_with_one_empty_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("staged");
    std::fs::write(&file, "download").unwrap();
    let placed = place_with(&file, &dir.path().join("a.txt"), |file, name| {
        claim_name_and_move(file, name, || {}, |_, _| false)
    });
    assert_eq!(placed.unwrap_err().kind(), std::io::ErrorKind::Unsupported);
    assert_eq!(listing(dir.path()), ["a.txt", "staged"]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "download");
}

#[test]
fn a_disk_that_forgets_its_own_files_gets_three_tries_and_taken_names_do_not_count() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("staged");
    let target = dir.path().join("a.txt");
    std::fs::write(&file, "download").unwrap();
    let taken = 5;
    for name in crate::downloads::placed_candidates(&target).take(taken) {
        std::fs::write(name, "another file").unwrap();
    }
    let forgets = |file: &Path, name: &Path| {
        let looks = std::cell::Cell::new(0);
        claim_name_and_move(
            file,
            name,
            || {},
            |claimed, name| {
                looks.set(looks.get() + 1);
                looks.get() == 1 && still_claimed(claimed, name)
            },
        )
    };
    let placed = place_with(&file, &target, forgets);
    assert_eq!(placed.unwrap_err().kind(), std::io::ErrorKind::Unsupported);
    assert_eq!(listing(dir.path()).len(), 1 + taken + CLAIMS_LOST_AT_MOST);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "download");
    let placed = place_with(&file, &target, |file, name| {
        claim_name_and_move(file, name, || {}, still_claimed)
    });
    assert_eq!(placed.unwrap(), dir.path().join("a (8).txt"));
}

#[test]
fn a_name_claimed_for_a_download_never_costs_another_file() {
    let dir = tempfile::tempdir().unwrap();
    a_name_is_claimed_only_while_free(dir.path());
    one_swapped_name_leads_to_the_next(dir.path());
}

fn hdiutil(what: &str, args: &[&str]) {
    const RESOURCE_BUSY: i32 = 16;
    for attempt in 1..=5 {
        let status = std::process::Command::new("/usr/bin/hdiutil")
            .args(args)
            .status()
            .unwrap();
        if status.success() {
            return;
        }
        assert_eq!(status.code(), Some(RESOURCE_BUSY), "{what}");
        std::thread::sleep(std::time::Duration::from_secs(attempt));
    }
    panic!("{what}: hdiutil stayed busy");
}

struct Disk(tempfile::TempDir);

impl Disk {
    fn exfat() -> Self {
        let disk = Self(tempfile::tempdir().unwrap());
        let folder = disk.folder();
        std::fs::create_dir(&folder).unwrap();
        let image = disk.0.path().join("disk.dmg");
        let (image, folder) = (image.to_str().unwrap(), folder.to_str().unwrap());
        let size = ["-size", "10m", "-fs", "ExFAT", "-volname", "ardia-test"];
        hdiutil(
            "make an ExFAT disk image",
            &[&["create", "-quiet"], &size[..], &[image]].concat(),
        );
        hdiutil(
            "attach it as a disk",
            &[
                "attach",
                "-quiet",
                "-nobrowse",
                "-mountpoint",
                folder,
                image,
            ],
        );
        disk
    }

    fn folder(&self) -> PathBuf {
        self.0.path().join("disk")
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = std::process::Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(self.folder())
            .status();
    }
}

#[test]
fn a_download_to_an_exfat_disk_lands_and_never_costs_another_file() {
    let disk = Disk::exfat();
    let folder = disk.folder().join("Downloads");
    std::fs::create_dir(&folder).unwrap();
    let target = folder.join("a.txt");
    let marked = |file: &Path| {
        let mark = std::process::Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(file)
            .output();
        mark.is_ok_and(|mark| mark.status.success() && !mark.stdout.is_empty())
    };
    for (n, landed) in ["a.txt", "a (1).txt", "a (2).txt"].iter().enumerate() {
        let staging = folder.join(".ardia-download-s34");
        std::fs::create_dir(&staging).unwrap();
        let staged = staging.join("a.txt");
        std::fs::write(&staged, format!("download {n}")).unwrap();
        mark_downloaded(&staged, "https://example.com/a.txt", None, false);
        let placed = settle_staged(&staging, &staged, &target, None, || {}).unwrap();
        assert_eq!(placed, folder.join(landed));
        assert!(marked(&placed), "{landed} is marked as downloaded");
        assert!(!staging.exists());
    }
    for (n, landed) in ["a.txt", "a (1).txt", "a (2).txt"].iter().enumerate() {
        let kept = std::fs::read_to_string(folder.join(landed)).unwrap();
        assert_eq!(kept, format!("download {n}"));
    }
    assert_eq!(without_disk_notes(&folder).len(), 3);

    let empty = disk.folder().join("Claims");
    std::fs::create_dir(&empty).unwrap();
    a_name_is_claimed_only_while_free(&empty);
    one_swapped_name_leads_to_the_next(&empty);
}
