use crate::common::named;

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
