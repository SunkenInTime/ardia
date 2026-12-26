use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moment {
    HeadsFor(u8),
    Asks(u8),
    AsksForRepair,
    Commits { newest: bool, left_behind: bool },
}

const MOMENTS: [Moment; 9] = [
    Moment::HeadsFor(0),
    Moment::HeadsFor(1),
    Moment::Asks(0),
    Moment::Asks(1),
    Moment::AsksForRepair,
    Moment::Commits {
        newest: true,
        left_behind: true,
    },
    Moment::Commits {
        newest: true,
        left_behind: false,
    },
    Moment::Commits {
        newest: false,
        left_behind: true,
    },
    Moment::Commits {
        newest: false,
        left_behind: false,
    },
];

#[test]
fn in_every_order_a_history_step_is_repaired_once_and_a_repair_never() {
    const LENGTH: u32 = 6;
    let mut repairs = 0;
    for order in 0..MOMENTS.len().pow(LENGTH) {
        let mut step = HistoryStep::<usize, u8>::default();
        let mut entries: Vec<u8> = Vec::new();
        let mut repairing: Option<(usize, u8)> = None;
        let mut repaired: Vec<usize> = Vec::new();
        let mut log: Vec<Moment> = Vec::new();
        for at in 0..LENGTH {
            let moment = MOMENTS[order / MOMENTS.len().pow(at) % MOMENTS.len()];
            let before = log.last().copied();
            let before_that = log.len().checked_sub(2).map(|at| log[at]);
            log.push(moment);
            match moment {
                Moment::HeadsFor(entry) => step.heading_for(entry),
                Moment::Asks(entry) => {
                    entries.push(entry);
                    step.asked(entries.len() - 1, |a, b| a == b, |to| *to == entry);
                }
                Moment::AsksForRepair => {
                    let Some((navigation, entry)) = repairing else {
                        break;
                    };
                    step.heading_for(entry);
                    step.asked(navigation, |a, b| a == b, |to| *to == entry);
                }
                Moment::Commits {
                    newest,
                    left_behind,
                } => {
                    let back = if newest { 1 } else { 2 };
                    let Some(navigation) = entries.len().checked_sub(back) else {
                        break;
                    };
                    let entry = entries[navigation];
                    step.committed(|asked| *asked == navigation, |_| left_behind);
                    let missed = step.missed().copied();
                    let straight = newest
                        && before == Some(Moment::Asks(entry))
                        && before_that == Some(Moment::HeadsFor(entry));
                    if straight {
                        assert_eq!(missed.is_some(), left_behind, "{log:?}");
                    }
                    let Some(target) = missed else {
                        continue;
                    };
                    assert!(left_behind && target == entry, "{log:?}");
                    assert!(!repaired.contains(&navigation), "{log:?}");
                    assert_ne!(Some((navigation, entry)), repairing, "{log:?}");
                    repaired.push(navigation);
                    entries.push(entry);
                    repairing = Some((entries.len() - 1, entry));
                    step.repairing(repairing.map(|(navigation, _)| navigation));
                    repairs += 1;
                }
            }
        }
    }
    assert!(repairs > 1_000, "only {repairs} repairs");
}
