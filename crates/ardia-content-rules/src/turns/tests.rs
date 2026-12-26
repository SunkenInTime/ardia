use std::path::Path;

use super::*;
use crate::user_filters::{RejectedUserFilters, UserFilters};
use crate::{Settings, compile_guard, filter_files, read_settings, write_settings};

const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

fn in_every_order<T: PartialEq + std::fmt::Debug>(
    states: [T; 3],
    write: impl Fn(&Path, &T) -> io::Result<()>,
    read: impl Fn(&Path) -> T,
) {
    for wanted in 0..27 {
        let wanted = [wanted / 9, wanted / 3 % 3, wanted % 3].map(|at| &states[at]);
        for order in ORDERS {
            let dir = tempfile::tempdir().expect("temp dir");
            let base = dir.path().join("made by the first save");
            let mut turns = Turns::default();
            let mut waiting = wanted.map(|state| Some((turns.take(), state)));
            for (done, at) in order.into_iter().enumerate() {
                let (turn, state) = waiting[at].take().expect("runs once");
                let newest_yet = order[..done].iter().all(|earlier| *earlier < at);
                assert_eq!(turn.run(|| write(&base, state).expect("saved")), newest_yet);
                let newest = order[..=done].iter().max().expect("one ran");
                assert_eq!(&read(&base), wanted[*newest], "{wanted:?} in {order:?}");
            }
        }
    }
}

#[test]
fn the_newest_filters_stay_in_whatever_order_their_saves_run() {
    let filters = |digest: &str| UserFilters {
        digest: digest.into(),
        ..UserFilters::default()
    };
    in_every_order(
        [filters("a"), UserFilters::default(), filters("b")],
        filter_files::write,
        filter_files::read,
    );
}

#[test]
fn the_newest_refused_filters_stay_in_whatever_order_their_saves_run() {
    let rejected = |digest: &str| {
        Some(RejectedUserFilters {
            digest: digest.into(),
            error: "refused".into(),
            rules: Some(vec![digest.into()]),
        })
    };
    in_every_order(
        [rejected("a"), rejected("b"), rejected("c")],
        |base, rejected| {
            filter_files::write_rejected(base, rejected.as_ref().expect("a search result"))
        },
        filter_files::read_rejected,
    );
}

#[test]
fn the_newest_settings_stay_in_whatever_order_their_saves_run() {
    let settings = |host: &str, enabled| Settings {
        enabled,
        allowed_hosts: vec![host.into()],
        ..Settings::default()
    };
    in_every_order(
        [
            settings("a.test", true),
            settings("b.test", false),
            settings("c.test", true),
        ],
        write_settings,
        read_settings,
    );
}

#[test]
fn the_newest_marker_stays_in_whatever_order_its_saves_run() {
    let marker = |key: &str| compile_guard::next_attempt(None, key);
    in_every_order(
        [marker("a"), None, marker("b")],
        |base, marker| compile_guard::write(base, marker.as_ref()),
        compile_guard::read,
    );
}

#[test]
fn a_file_that_cannot_be_replaced_or_removed_is_reported_and_leaves_no_partial_one() {
    let dir = tempfile::tempdir().expect("temp dir");
    let base = dir.path().join("rules");
    replace_file(&base, "gone.json", None).expect("nothing to remove");
    std::fs::create_dir_all(base.join("blocked.json/inside")).expect("a folder in the way");
    replace_file(&base, "blocked.json", None).expect_err("not a file");
    replace_file(&base, "blocked.json", Some(vec![1])).expect_err("not a file");
    assert!(!base.join(".blocked.json.partial").exists());
    std::fs::write(dir.path().join("file"), "").expect("a file");
    replace_file(&dir.path().join("file"), "a.json", Some(vec![1])).expect_err("no folder");
}

#[test]
fn a_newer_save_waits_until_the_older_one_has_finished_writing() {
    let mut turns = Turns::default();
    let (older, newer) = (turns.take(), turns.take());
    let seen = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let mut waiting = None;
        older.run(|| {
            assert!(newer.newest.try_lock().is_err(), "both could write at once");
            waiting = Some(scope.spawn(|| newer.run(|| seen.lock().unwrap().push("newer"))));
            seen.lock().unwrap().push("older");
        });
        assert!(waiting.unwrap().join().unwrap());
    });
    assert_eq!(*seen.lock().unwrap(), ["older", "newer"]);
}
