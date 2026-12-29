use crate::common::{named, own_folder};

const GROUPS: [(&str, u8); 3] = [("back_stops", 1), ("back_loads", 2), ("stop_waits", 3)];

fn chosen(wanted: &str) -> Vec<u8> {
    named(&GROUPS, wanted)
        .map(|found| found.iter().map(|(_, group)| *group).collect())
        .unwrap_or_default()
}

#[test]
fn a_name_picks_every_group_that_contains_it_in_their_own_order() {
    assert_eq!(chosen("back_loads"), [2]);
    assert_eq!(chosen("back"), [1, 2]);
    assert_eq!(chosen("stop"), [1, 3]);
}

#[test]
fn a_name_that_picks_nothing_fails_and_lists_every_group() {
    for wanted in ["", "bakc"] {
        let problem = named(&GROUPS, wanted).expect_err("nothing is named like it");
        assert!(problem.contains(&format!("{wanted:?}")), "{problem}");
        for (name, _) in GROUPS {
            assert!(problem.contains(name), "{problem}");
        }
    }
}

#[test]
fn runs_at_the_same_time_never_share_a_folder_and_a_finished_one_leaves_its_place() {
    let root = tempfile::tempdir().expect("a scratch folder");
    let first = own_folder(root.path(), "videos").expect("the first run's folder");
    let second = own_folder(root.path(), "videos").expect("the second run's folder");
    let other = own_folder(root.path(), "pages").expect("another part's folder");
    assert_ne!(first.path(), second.path());
    assert_ne!(first.path(), other.path());
    std::fs::write(first.path().join("cookies"), "left").expect("a file of the first run");
    let place = first.path().to_path_buf();
    drop(first);
    assert!(!place.exists());
    assert!(second.path().is_dir());
    let next = own_folder(root.path(), "videos").expect("the next run's folder");
    assert_eq!(next.path(), place);
    assert!(!place.join("cookies").exists());
}

#[test]
fn a_place_that_cannot_be_cleared_is_an_error() {
    let root = tempfile::tempdir().expect("a scratch folder");
    std::fs::write(root.path().join("videos-0"), "in the way").expect("a file in its place");
    let problem = own_folder(root.path(), "videos").err().expect("no folder");
    assert_eq!(problem.kind(), std::io::ErrorKind::NotADirectory);
}
