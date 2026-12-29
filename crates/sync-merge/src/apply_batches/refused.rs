use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Elsewhere {
    since: f64,
    too_late_to_land: bool,
}

#[derive(Clone, Copy)]
pub struct Look<'a> {
    pub launch: Launch<'a>,
    pub ended: f64,
}

struct Older {
    at: usize,
    key: String,
    newest: String,
}

fn text_of(step: &Step) -> &str {
    step.1.as_deref().unwrap_or(ABSENT)
}

fn older_refusals(state: &ScopeState, prefix: &str, launch: &str) -> Vec<Older> {
    let list = state.applying.as_deref().unwrap_or_default();
    let mut refused: Vec<usize> = (0..list.len())
        .filter(|&at| list[at].l == launch && list[at].p == prefix && list[at].f.is_some())
        .collect();
    if refused.len() < 2 {
        return Vec::new();
    }
    refused.sort_by_key(|&at| std::cmp::Reverse(list[at].id));
    let newest = held_steps(state, prefix, launch);
    let mut older = Vec::new();
    for at in refused {
        let batch = &list[at];
        for key in batch.k.keys() {
            if batch.settled.contains(key) || batch.superseded.contains(key) {
                continue;
            }
            if let Some((id, step)) = newest.get(key.as_str())
                && *id > batch.id
            {
                older.push(Older {
                    at,
                    key: key.clone(),
                    newest: text_of(step).to_owned(),
                });
            }
        }
    }
    older
}

fn ripe(elsewhere: &Elsewhere, launch: Launch) -> bool {
    launch.monotonic - elsewhere.since >= launch.native_save_ms
}

pub fn retried(state: &mut ScopeState, held: &[HeldBatch]) {
    for batch in state.applying.iter_mut().flatten() {
        for (_, keys) in held.iter().filter(|(id, _)| *id == batch.id) {
            batch.elsewhere.retain(|key, _| !keys.contains(key));
        }
    }
}

pub fn look_due(state: &ScopeState, prefix: &str, launch: Launch) -> bool {
    let list = state.applying.as_deref().unwrap_or_default();
    older_refusals(state, prefix, launch.id).iter().any(|old| {
        let seen = list[old.at].elsewhere.get(&old.key);
        seen.is_none_or(|seen| ripe(seen, launch))
    })
}

pub fn forget_refused(state: &mut ScopeState, prefix: &str, extraction: &Extraction, look: Look) {
    let older = older_refusals(state, prefix, look.launch.id);
    let Some(list) = state.applying.as_mut().filter(|_| !older.is_empty()) else {
        return;
    };
    let mut local: HashMap<String, Option<String>> = HashMap::new();
    let mut recognized: HashSet<String> = HashSet::new();
    let mut gone: HashMap<usize, HashSet<String>> = HashMap::new();
    for Older { at, key, newest } in older {
        let local = local.entry(key.clone()).or_insert_with(|| {
            let hidden = extraction.ignore.as_ref().is_some_and(|i| i(&key));
            (!hidden).then(|| native_json(extraction, &key))
        });
        let batch = &mut list[at];
        let here = local.as_ref().is_none_or(|local| {
            local == text_of(&batch.k[&key]) && *local != newest && recognized.insert(key.clone())
        });
        let fresh = Elsewhere {
            since: look.ended,
            too_late_to_land: false,
        };
        let seen = batch.elsewhere.entry(key.clone()).or_insert(fresh);
        if here {
            *seen = fresh;
        } else if ripe(seen, look.launch) && seen.too_late_to_land {
            gone.entry(at).or_default().insert(key);
        } else if ripe(seen, look.launch) {
            *seen = Elsewhere {
                too_late_to_land: true,
                ..fresh
            };
        }
    }
    let mut dropped = 0;
    let mut emptied = Vec::new();
    for (at, keys) in gone {
        let batch = &mut list[at];
        let cut = batch.k.keys().filter(|key| keys.contains(*key)).cloned();
        batch.cut.get_or_insert_with(Vec::new).extend(cut);
        batch.k.retain(|key, _| !keys.contains(key));
        batch.elsewhere.retain(|key, _| !keys.contains(key));
        dropped += keys.len() as u64;
        if batch.k.is_empty() {
            emptied.push(batch.id);
        }
    }
    state.runtime.steps_dropped += dropped;
    for id in emptied {
        drop_batch(state, id);
    }
}
