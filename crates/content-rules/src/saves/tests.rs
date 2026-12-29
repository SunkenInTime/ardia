use std::time::Duration;

use super::*;
use crate::turns::Turns;

const FILES: [&str; 2] = ["a", "b"];
const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

fn here(job: Job) -> io::Result<()> {
    job();
    Ok(())
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

type Disk = Arc<Mutex<BTreeMap<&'static str, usize>>>;

fn write(disk: &Disk, file: &'static str, save: usize, refusals: usize) -> Write {
    let (disk, left) = (disk.clone(), Mutex::new(refusals));
    Box::new(move || {
        let mut left = left.lock().unwrap();
        if *left > 0 {
            *left -= 1;
            return Err(io::ErrorKind::StorageFull.into());
        }
        disk.lock().unwrap().insert(file, save);
        Ok(())
    })
}

#[test]
fn every_order_and_refusal_of_three_saves_ends_with_the_newest_or_says_so() {
    for case in 0..6usize.pow(3) {
        let saves_of = [case % 6, case / 6 % 6, case / 36].map(|one| (FILES[one % 2], one / 2));
        for order in ORDERS {
            let (saves, disk) = (Arc::new(Saves::default()), Disk::default());
            let mut turns = BTreeMap::from(FILES.map(|file| (file, Turns::default())));
            let mut waiting = [0, 1, 2].map(|save| {
                let turn = turns.get_mut(saves_of[save].0).unwrap().take();
                Some((saves.begin(), turn))
            });
            for save in order {
                assert_eq!(saves.settle_by(Instant::now(), here), Ended::StillSaving);
                let (saving, turn) = waiting[save].take().unwrap();
                let (file, refusals) = saves_of[save];
                saving.run(file, turn, write(&disk, file, save, refusals));
            }
            let ended = saves.settle_by(Instant::now(), here);
            let newest = FILES.map(|file| (0..3).rfind(|save| saves_of[*save].0 == file));
            let kept = |save: &Option<usize>| save.is_none_or(|save| saves_of[save].1 < 2);
            let wanted = if newest.iter().all(kept) {
                Ended::Saved
            } else {
                Ended::Refused
            };
            assert_eq!(ended, wanted, "{saves_of:?} in {order:?}");
            for (file, newest) in FILES.into_iter().zip(newest) {
                if kept(&newest) {
                    let on_disk = disk.lock().unwrap().get(file).copied();
                    assert_eq!(on_disk, newest, "{file} of {saves_of:?} in {order:?}");
                }
            }
        }
    }
}

#[test]
fn a_save_that_is_not_repeated_leaves_nothing_for_the_quit() {
    let (saves, disk, mut turns) = (
        Arc::new(Saves::default()),
        Disk::default(),
        Turns::default(),
    );
    let (older, newer) = (turns.take(), turns.take());
    saves.begin().run("a", older, write(&disk, "a", 0, 2));
    saves.begin().run_once("a", newer, write(&disk, "a", 1, 1));
    assert_eq!(saves.settle_by(Instant::now(), here), Ended::Saved);
    assert!(disk.lock().unwrap().is_empty());
}

#[test]
fn a_quit_waits_for_a_save_that_is_still_running() {
    let (saves, disk, mut turns) = (
        Arc::new(Saves::default()),
        Disk::default(),
        Turns::default(),
    );
    let (saving, turn) = (saves.begin(), turns.take());
    let slow = write(&disk, "a", 7, 0);
    std::thread::scope(|scope| {
        let (asked, waits) = std::sync::mpsc::channel();
        scope.spawn(move || {
            waits.recv().unwrap();
            saving.run("a", turn, slow);
        });
        assert_eq!(saves.settle_by(Instant::now(), here), Ended::StillSaving);
        asked.send(()).unwrap();
        assert_eq!(saves.settle_by(soon(), here), Ended::Saved);
    });
    assert_eq!(disk.lock().unwrap()["a"], 7);
}

#[test]
fn a_quit_that_cannot_try_again_says_so() {
    let (saves, disk, mut turns) = (
        Arc::new(Saves::default()),
        Disk::default(),
        Turns::default(),
    );
    saves
        .begin()
        .run("a", turns.take(), write(&disk, "a", 0, 1));
    let none_left = |_: Job| Err(io::ErrorKind::WouldBlock.into());
    assert_eq!(saves.settle_by(Instant::now(), none_left), Ended::Refused);
    saves
        .begin()
        .run("a", turns.take(), write(&disk, "a", 0, 1));
    for once in [false, true] {
        let (saving, newer) = (saves.begin(), turns.take());
        let write = write(&disk, "a", 1, 0);
        if once {
            saving.run_once("a", newer, write);
        } else {
            saving.run("a", newer, write);
        }
        assert_eq!(saves.settle_by(Instant::now(), none_left), Ended::Saved);
        saves
            .begin()
            .run("a", turns.take(), self::write(&disk, "a", 2, 1));
    }
    assert_eq!(saves.settle_by(Instant::now(), none_left), Ended::Refused);
    let kept = std::cell::RefCell::new(None);
    saves
        .begin()
        .run("a", turns.take(), write(&disk, "a", 1, 1));
    let hangs = |job: Job| {
        kept.replace(Some(job));
        Ok(())
    };
    assert_eq!(saves.settle_by(Instant::now(), hangs), Ended::StillSaving);
}
