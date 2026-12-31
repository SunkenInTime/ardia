use super::parts::{Merged, Missing, Place, merge_all};
use super::*;

pub(super) type Replaced = HashMap<String, Option<SyncRecord>>;

const MOST_INTERRUPTIONS: u32 = 3;

pub(super) struct Lost {
    since: Millis,
    place: Place,
}

struct Before {
    skipped_oversized: IndexMap<String, String>,
    vv: BTreeMap<String, u64>,
    extra: BTreeMap<String, Vec<u64>>,
    files: IndexMap<String, FileMeta>,
    seen: BTreeMap<String, Millis>,
    retry_at: HashMap<String, Millis>,
}

impl ScopeRuntime {
    pub(super) fn count_record_write(&mut self, key: &str, keys_changed: bool) {
        self.settled.count_write();
        if keys_changed {
            self.record_keys.forget_of(key);
        }
    }

    pub(super) fn keep_replaced(&mut self, key: &str, old: Option<SyncRecord>) {
        if let Some(replaced) = &mut self.replaced
            && !replaced.contains_key(key)
        {
            replaced.insert(key.to_owned(), old);
        }
    }
}

impl Before {
    fn of(state: &mut ScopeState) -> Before {
        state.runtime.replaced = Some(Replaced::new());
        Before {
            skipped_oversized: state.skipped_oversized.clone(),
            vv: state.vv.clone(),
            extra: state.extra.clone(),
            files: state.files.clone(),
            seen: state.seen.clone(),
            retry_at: state.runtime.retry_at.clone(),
        }
    }

    fn put_back(self, state: &mut ScopeState) {
        let replaced = state.runtime.replaced.take().unwrap_or_default();
        state
            .records
            .retain(|key, _| !matches!(replaced.get(key), Some(None)));
        for (key, old) in replaced {
            if let Some(old) = old {
                state.records.insert(key, old);
            }
        }
        state.runtime.settled.count_write();
        state.runtime.record_keys.forget_all();
        state.skipped_oversized = self.skipped_oversized;
        state.vv = self.vv;
        state.extra = self.extra;
        state.files = self.files;
        state.seen = self.seen;
        state.runtime.retry_at = self.retry_at;
    }
}

pub(super) fn look(
    state: &ScopeState,
    transport: &dyn Transport,
    scope: &str,
    known: &dyn Fn(&FileMeta) -> bool,
) -> Result<Overview, TransportError> {
    let at_once = state.runtime.interruptions > MOST_INTERRUPTIONS;
    if state.runtime.retry_at.is_empty() && state.files.values().all(known) {
        return if at_once {
            transport
                .read_known(scope, &state.files)
                .map(Overview::whole)
        } else {
            transport.overview_known(scope, &state.files)
        };
    }
    let files = state.files.iter().filter(|(_, file)| known(file));
    let ids = files.map(|(id, _)| id).chain(state.runtime.retry_at.keys());
    let ids: Vec<String> = ids.cloned().collect();
    if at_once {
        transport.read(scope, &ids).map(Overview::whole)
    } else {
        transport.overview(scope, &ids)
    }
}

pub(super) fn merge_or_undo(
    state: &mut ScopeState,
    clock: &mut Clock,
    transport: &dyn Transport,
    scope: &str,
    overview: Overview,
    options: &ScopeOptions,
) -> Result<Merged, TransportError> {
    if overview.too_much_at_once.is_empty() {
        let merged = merge_all(
            state,
            clock,
            transport,
            scope,
            overview,
            Missing::EndsTheRound,
        )?;
        state.runtime.interruptions = 0;
        return Ok(merged);
    }
    let backlog = overview.too_much_at_once.iter();
    let backlog: Vec<(String, Place)> = backlog
        .filter_map(|file| Some((file.id().to_owned(), file.place()?.clone())))
        .collect();
    let missing = if state.runtime.interruptions < MOST_INTERRUPTIONS {
        Missing::EndsTheRound
    } else {
        Missing::IsPending
    };
    let before = Before::of(state);
    let merged = merge_all(state, clock, transport, scope, overview, missing);
    let read: HashSet<&String> = merged.iter().flat_map(|merged| &merged.read).collect();
    let found_any = backlog.iter().any(|(id, _)| read.contains(id));
    let since = (options.through_sleep)();
    for (id, place) in backlog {
        if !read.contains(&id) {
            let lost = Lost { since, place };
            state.runtime.lost.entry(id).or_insert(lost);
        }
    }
    if merged.is_err() {
        before.put_back(state);
    } else {
        state.runtime.replaced = None;
    }
    state.runtime.interruptions = if found_any {
        0
    } else {
        state.runtime.interruptions + 1
    };
    merged
}

impl ScopeState {
    pub(super) fn keep_dropped<K: AsRef<str>>(&mut self, keys: &[K]) {
        if self.runtime.replaced.is_none() {
            return;
        }
        for key in keys {
            let old = self.records.get(key.as_ref()).cloned();
            if old.is_some() {
                self.runtime.keep_replaced(key.as_ref(), old);
            }
        }
    }

    pub fn waits_for_lost_files(&self) -> bool {
        !self.runtime.lost.is_empty()
    }

    pub(super) fn forget_found_files(&mut self, read: &[String], options: &ScopeOptions) {
        let mut lost = std::mem::take(&mut self.runtime.lost);
        if lost.is_empty() {
            return;
        }
        let now = (options.through_sleep)();
        let read: HashSet<&String> = read.iter().collect();
        lost.retain(|id, file| {
            let found = read.contains(id) || file.place.is_merged(self);
            !found && now.saturating_sub(file.since) <= options.damaged_give_up
        });
        self.runtime.lost = lost;
    }
}

#[cfg(test)]
#[path = "interrupted_tests.rs"]
mod tests;
