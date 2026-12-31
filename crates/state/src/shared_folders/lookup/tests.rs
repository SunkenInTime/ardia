use super::*;
use crate::shared_folders::{LocalEntry, merge_folder, plan_files};

fn inserted_one_by_one(primary: &[u8], other: &[u8]) -> Vec<u8> {
    let mut out = primary.to_vec();
    for (index, item) in other.iter().enumerate() {
        if out.contains(item) {
            continue;
        }
        let at = other[..index]
            .iter()
            .rev()
            .find_map(|earlier| out.iter().position(|held| held == earlier))
            .map_or(0, |at| at + 1);
        out.insert(at, *item);
    }
    out
}

fn lists(symbols: u8, longest: usize) -> Vec<Vec<u8>> {
    let mut all = vec![Vec::new()];
    let mut from = 0;
    for _ in 0..longest {
        let until = all.len();
        for at in from..until {
            for symbol in 0..symbols {
                let mut next = all[at].clone();
                next.push(symbol);
                all.push(next);
            }
        }
        from = until;
    }
    all
}

#[test]
fn weaving_matches_inserting_one_by_one_for_every_short_list() {
    let all = lists(4, 4);
    assert_eq!(all.len(), 341);
    for primary in &all {
        for other in &all {
            assert_eq!(
                weave(primary, other),
                inserted_one_by_one(primary, other),
                "{primary:?} and {other:?}"
            );
        }
    }
}

const FILES: [&str; 2] = ["a", "b"];
const IDS: [&str; 2] = ["1", "2"];

fn held_ids(shape: usize) -> Vec<&'static str> {
    (0..2)
        .filter(|bit| shape >> bit & 1 == 1)
        .map(|bit| IDS[bit])
        .collect()
}

fn has_ids(index: usize) -> bool {
    index != 1
}

fn searched_one_by_one(wanted: &[usize], offered: &[usize]) -> Vec<Option<usize>> {
    let mut found = vec![None; wanted.len()];
    let mut used = Vec::new();
    for (slot, shape) in found.iter_mut().zip(wanted) {
        let mut score = 0;
        for (index, other) in offered.iter().enumerate() {
            let shared = (shape & other & 3).count_ones();
            let named = shape >> 2 == other >> 2;
            if !used.contains(&index)
                && has_ids(index)
                && (shared > score || (shared > 0 && shared == score && named))
            {
                *slot = Some(index);
                score = shared;
            }
        }
        used.extend(*slot);
    }
    for by_child in [false, true] {
        for (slot, shape) in found.iter_mut().zip(wanted) {
            if slot.is_none() {
                *slot = (0..offered.len()).find(|index| {
                    let matches = if by_child {
                        shape & offered[*index] & 3 != 0
                    } else {
                        shape >> 2 == offered[*index] >> 2
                    };
                    !used.contains(index) && matches
                });
                used.extend(*slot);
            }
        }
    }
    found
}

#[test]
fn folders_match_like_a_search_through_every_offered_folder() {
    for wanted in 0..64 {
        let wanted = [wanted % 8, wanted / 8];
        for offered in 0..512 {
            let offered = [offered % 8, offered / 8 % 8, offered / 64];
            let base: Vec<BaseEntry> = wanted
                .iter()
                .enumerate()
                .map(|(key, shape)| BaseEntry::Dir {
                    key: key.to_string(),
                    file: FILES[shape >> 2].into(),
                    name: String::new(),
                    children: held_ids(*shape)
                        .into_iter()
                        .map(|id| BaseEntry::Link {
                            key: format!("{key}-{id}"),
                            file: id.into(),
                            name: String::new(),
                            url: String::new(),
                            id: Some(id.into()),
                        })
                        .collect(),
                })
                .collect();
            let levels: Vec<RemoteLevel> = offered
                .iter()
                .enumerate()
                .map(|(index, shape)| RemoteLevel {
                    entries: held_ids(*shape)
                        .into_iter()
                        .map(|id| RemoteEntry::Link {
                            file: id.into(),
                            url: String::new(),
                            id: has_ids(index).then(|| id.into()),
                        })
                        .collect(),
                    ..RemoteLevel::default()
                })
                .collect();
            let places: Vec<(Path, &RemoteLevel, &str)> = levels
                .iter()
                .enumerate()
                .map(|(index, level)| (vec![index], level, FILES[offered[index] >> 2]))
                .collect();
            let mut dirs = HashMap::new();
            match_dirs(&base, &places, &mut dirs);
            let found: Vec<Option<usize>> = (0..wanted.len())
                .map(|key| dirs.get(&key.to_string()).map(|path| path[0]))
                .collect();
            assert_eq!(
                found,
                searched_one_by_one(&wanted, &offered),
                "{wanted:?} in {offered:?}"
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Round {
    Synced,
    Joining,
    Renamed,
    NewIds,
    Folders,
}

fn steps(round: Round, count: usize) -> usize {
    let file = |i: usize| match round {
        Round::Renamed => format!("Renamed {i}.webloc"),
        _ => format!("Link {i}.webloc"),
    };
    let id = |i: usize| match round {
        Round::NewIds => None,
        _ => Some(format!("id-{i}")),
    };
    let url = |i: usize| format!("https://team.example/{i}");
    let base_link = |i: usize| BaseEntry::Link {
        key: format!("key-{i}"),
        file: format!("Link {i}.webloc"),
        name: format!("Link {i}"),
        url: url(i),
        id: Some(format!("id-{i}")),
    };
    let local_link = |i: usize| LocalEntry::Link {
        key: format!("key-{i}"),
        name: format!("Link {i}"),
        url: url(i),
    };
    let remote_link = |i: usize| RemoteEntry::Link {
        file: file(i),
        url: url(i),
        id: id(i),
    };
    let folders = matches!(round, Round::Folders);
    let base: Vec<BaseEntry> = match round {
        Round::Joining => Vec::new(),
        Round::Folders => (0..count)
            .map(|i| BaseEntry::Dir {
                key: format!("dir-{i}"),
                file: format!("Folder {i}"),
                name: format!("Folder {i}"),
                children: vec![base_link(i)],
            })
            .collect(),
        _ => (0..count).map(base_link).collect(),
    };
    let local: Vec<LocalEntry> = (0..count)
        .map(|i| match folders {
            true => LocalEntry::Dir {
                key: format!("dir-{i}"),
                name: format!("Folder {i}"),
                children: vec![local_link(i)],
            },
            false => local_link(i),
        })
        .collect();
    let remote = RemoteLevel {
        entries: (0..count)
            .map(|i| match folders {
                true => RemoteEntry::Dir {
                    file: format!("Folder {i}"),
                    level: RemoteLevel {
                        entries: vec![remote_link(i)],
                        ..RemoteLevel::default()
                    },
                },
                false => remote_link(i),
            })
            .collect(),
        ..RemoteLevel::default()
    };
    STEPS.with(|steps| steps.set(0));
    let merged = merge_folder(&base, &local, &remote);
    assert_eq!(merged.level.entries.len(), count);
    assert_eq!(plan_files(&merged.level, &base, 0).base.len(), count);
    STEPS.with(std::cell::Cell::get)
}

#[test]
fn a_merge_looks_at_each_link_a_fixed_number_of_times() {
    for round in [
        Round::Synced,
        Round::Joining,
        Round::Renamed,
        Round::NewIds,
        Round::Folders,
    ] {
        let few = steps(round, 50);
        let many = steps(round, 400);
        assert!(few >= 50, "{round:?} counted only {few} steps");
        assert!(
            many <= few * 8 + 8,
            "{round:?}: {few} steps for 50 links and {many} for 400"
        );
    }
}
