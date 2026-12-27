use super::*;

pub(super) const TURN: Millis = 2 * 60_000;
const MOST_TURNS: usize = 5;

pub(super) struct Wait {
    behind: Option<String>,
    since: Millis,
}

pub fn put_back(scopes: &mut IndexMap<String, ScopeState>, saved: IndexMap<String, ScopeState>) {
    let mut live = std::mem::replace(scopes, saved);
    for (name, state) in scopes {
        if let Some(replaced) = live.get_mut(name) {
            state.runtime.snapshot_wait = replaced.runtime.snapshot_wait.take();
            state.runtime.clock = state.runtime.clock.or(replaced.runtime.clock);
        }
    }
}

fn turns_before(state: &ScopeState, device: &str) -> usize {
    let first = newest_snapshot(&state.files, None).map(|(_, file)| file.d.as_str());
    let mut devices: Vec<&str> = state.vv.keys().map(String::as_str).collect();
    devices.extend([device].into_iter().chain(first));
    devices.sort_unstable();
    devices.dedup();
    let place = |wanted: &str| devices.binary_search(&wanted).unwrap_or(0);
    let turns = place(device) + devices.len() - first.map_or(0, place);
    (turns % devices.len()).min(MOST_TURNS)
}

impl ScopeState {
    pub(super) fn may_write_snapshot(
        &mut self,
        device: &str,
        now: Millis,
        options: &ScopeOptions,
    ) -> bool {
        if !compaction_due(self, now, options) {
            return false;
        }
        let wait = options.snapshot_turn * turns_before(self, device) as Millis;
        let clock = (options.through_sleep)();
        let behind = newest_snapshot(&self.files, None).map(|(id, _)| id.clone());
        let waited = self.runtime.snapshot_wait.take();
        let since = waited
            .filter(|w| w.behind == behind)
            .map_or(clock, |w| w.since);
        self.runtime.snapshot_wait = Some(Wait { behind, since });
        clock.saturating_sub(since) >= wait
    }
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
