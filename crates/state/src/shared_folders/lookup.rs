use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

use super::{BaseEntry, Path, RemoteEntry, RemoteLevel};

#[cfg(test)]
thread_local! {
    pub(super) static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[inline]
pub(super) fn step() {
    #[cfg(test)]
    STEPS.with(|steps| steps.set(steps.get() + 1));
}

pub fn weave<T: Clone + Eq + Hash>(primary: &[T], other: &[T]) -> Vec<T> {
    let mut items: Vec<&T> = primary.iter().collect();
    let mut next: Vec<Option<usize>> = (1..=items.len())
        .map(|at| (at < items.len()).then_some(at))
        .collect();
    let mut first = (!items.is_empty()).then_some(0);
    let mut place: HashMap<&T, usize> = HashMap::with_capacity(primary.len() + other.len());
    for (at, item) in primary.iter().enumerate() {
        place.entry(item).or_insert(at);
    }
    let mut before: Option<usize> = None;
    for item in other {
        let at = match place.get(item) {
            Some(at) => *at,
            None => {
                let at = items.len();
                let after = match before {
                    Some(before) => next[before].replace(at),
                    None => first.replace(at),
                };
                items.push(item);
                next.push(after);
                place.insert(item, at);
                at
            }
        };
        before = Some(at);
    }
    std::iter::successors(first, |at| next[*at])
        .map(|at| items[at].clone())
        .collect()
}

pub(super) struct Candidates<K> {
    at: HashMap<K, VecDeque<usize>>,
}

impl<K: Eq + Hash> Candidates<K> {
    pub(super) fn new(entries: impl Iterator<Item = (K, usize)>) -> Self {
        let mut at: HashMap<K, VecDeque<usize>> = HashMap::new();
        for (key, index) in entries {
            at.entry(key).or_default().push_back(index);
        }
        Candidates { at }
    }

    pub(super) fn first(
        &mut self,
        key: &K,
        used: &HashSet<usize>,
        allowed: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let list = self.at.get_mut(key)?;
        while list.front().is_some_and(|index| used.contains(index)) {
            step();
            list.pop_front();
        }
        list.iter().copied().find(|index| {
            step();
            !used.contains(index) && allowed(*index)
        })
    }
}

fn link_ids<'a>(level: &'a RemoteLevel, out: &mut HashSet<&'a str>) {
    for entry in &level.entries {
        step();
        match entry {
            RemoteEntry::Link { id: Some(id), .. } => {
                out.insert(id);
            }
            RemoteEntry::Dir { level, .. } => link_ids(level, out),
            RemoteEntry::Link { .. } | RemoteEntry::Held { .. } => {}
        }
    }
}

fn base_link_ids<'a>(base: &'a [BaseEntry], out: &mut HashSet<&'a str>) {
    for entry in base {
        match entry {
            BaseEntry::Link { id: Some(id), .. } => {
                out.insert(id);
            }
            BaseEntry::Dir { children, .. } => base_link_ids(children, out),
            BaseEntry::Link { .. } => {}
        }
    }
}

pub(super) fn match_dirs(
    base: &[BaseEntry],
    offered: &[(Path, &RemoteLevel, &str)],
    dirs: &mut HashMap<String, Path>,
) {
    let wanted: Vec<(&str, &str, &[BaseEntry])> = base
        .iter()
        .filter_map(|entry| match entry {
            BaseEntry::Dir {
                key,
                file,
                children,
                ..
            } => Some((key.as_str(), file.as_str(), children.as_slice())),
            BaseEntry::Link { .. } => None,
        })
        .collect();
    let mut used: HashSet<usize> = HashSet::new();
    let mut holding: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, (_, level, _)) in offered.iter().enumerate() {
        let mut ids = HashSet::new();
        link_ids(level, &mut ids);
        for id in ids {
            holding.entry(id).or_default().push(index);
        }
    }
    for (key, file, children) in &wanted {
        let mut ids = HashSet::new();
        base_link_ids(children, &mut ids);
        let mut shared: HashMap<usize, usize> = HashMap::new();
        for index in ids.iter().filter_map(|id| holding.get(id)).flatten() {
            step();
            if !used.contains(index) {
                *shared.entry(*index).or_default() += 1;
            }
        }
        let best = shared.into_iter().max_by_key(|(index, count)| {
            let named = offered[*index].2 == *file;
            let rank = if named {
                *index as i64
            } else {
                -1 - *index as i64
            };
            (*count, named, rank)
        });
        if let Some((index, _)) = best {
            used.insert(index);
            dirs.insert((*key).to_owned(), offered[index].0.clone());
        }
    }
    let mut by_file = Candidates::new(
        offered
            .iter()
            .enumerate()
            .map(|(index, (_, _, file))| (*file, index)),
    );
    for (key, file, _) in &wanted {
        if !dirs.contains_key(*key)
            && let Some(index) = by_file.first(file, &used, |_| true)
        {
            used.insert(index);
            dirs.insert((*key).to_owned(), offered[index].0.clone());
        }
    }
    let mut by_child = Candidates::new(offered.iter().enumerate().flat_map(
        |(index, (_, level, _))| level.entries.iter().map(move |entry| (entry.file(), index)),
    ));
    for (key, _, children) in &wanted {
        if !dirs.contains_key(*key)
            && let Some(index) = children
                .iter()
                .filter_map(|child| by_child.first(&child.file(), &used, |_| true))
                .min()
        {
            used.insert(index);
            dirs.insert((*key).to_owned(), offered[index].0.clone());
        }
    }
}

#[cfg(test)]
mod tests;
