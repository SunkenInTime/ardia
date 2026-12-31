use super::*;
use crate::clocks::Clocks;

const LEAST_MOVE: Millis = 60_000;

#[derive(Clone, Copy, Default)]
pub(super) struct ClockWatch {
    began: Option<(Millis, Millis)>,
    moved: Millis,
    unsaved: Millis,
}

impl ClockWatch {
    pub(super) fn or(self, live: ClockWatch) -> ClockWatch {
        if self.began.is_some() { self } else { live }
    }

    pub(super) fn now(&self, wall: Millis, through_sleep: Millis) -> Millis {
        self.began.map_or(wall, |(at, passed)| {
            at.saturating_add(through_sleep.saturating_sub(passed))
        })
    }
}

impl ScopeState {
    pub(super) fn follow_clock(&mut self, wall: Millis, through_sleep: Millis) -> ClockWatch {
        let clock = &mut self.runtime.clock;
        let moved = wall.saturating_sub(clock.now(wall, through_sleep));
        if clock.began.is_none() || moved.saturating_abs() >= LEAST_MOVE {
            clock.began = Some((wall, through_sleep));
            clock.moved = clock.moved.saturating_add(moved);
            clock.unsaved = clock.unsaved.saturating_add(moved);
            self.move_waits(moved);
        }
        self.runtime.clock
    }

    fn move_waits(&mut self, moved: Millis) {
        let pending = self.pending_since.iter_mut().flat_map(IndexMap::values_mut);
        let saved = self.damaged.values_mut().chain(pending);
        for since in saved.chain(self.await_since.as_mut()) {
            *since = since.saturating_add(moved);
        }
    }

    pub fn follow_computer_clock(&mut self, clocks: Clocks) {
        self.follow_clock(clocks.wall, clocks.passed);
    }

    pub fn clone_with_clock(&self) -> ScopeState {
        let mut copy = self.clone();
        copy.runtime.clock = self.runtime.clock;
        copy
    }

    pub fn with_unsaved_moves_of(&self, live: &ScopeState) -> Option<ScopeState> {
        let moved = live.runtime.clock.unsaved;
        let mut state = (moved != 0).then(|| self.clone())?;
        state.move_waits(moved);
        (!state.same_rest(self)).then_some(state)
    }

    pub fn note_clock_moves_saved(&mut self) {
        self.runtime.clock.unsaved = 0;
    }

    pub fn take_clock_moves(&mut self) -> Millis {
        std::mem::take(&mut self.runtime.clock.moved)
    }

    pub fn waits_now(&self, clocks: Clocks) -> Millis {
        self.runtime.clock.now(clocks.wall, clocks.passed)
    }
}

pub fn restore_saved(
    scopes: &mut IndexMap<String, ScopeState>,
    mut saved: IndexMap<String, ScopeState>,
) {
    for (name, state) in &mut saved {
        let live = scopes.get(name);
        state.move_waits(live.map_or(0, |live| live.runtime.clock.unsaved));
    }
    put_back(scopes, saved);
}

pub fn note_saved_waits<'a>(
    saved: &IndexMap<String, ScopeState>,
    live: impl Iterator<Item = (&'a str, &'a mut ScopeState)>,
) {
    for (name, state) in live.filter(|(_, state)| state.runtime.clock.unsaved != 0) {
        let same = saved.get(name).is_some_and(|saved| {
            saved.damaged == state.damaged
                && saved.pending_since == state.pending_since
                && saved.await_since == state.await_since
        });
        if same {
            state.runtime.clock.unsaved = 0;
        }
    }
}

pub fn note_file_health(
    state: &mut ScopeState,
    read: &[String],
    unreadable: &[String],
    pending: &[String],
    present: &HashSet<String>,
    now: Millis,
    give_up: Millis,
) {
    let set_aside =
        |state: &ScopeState, id: &str| state.files.get(id).is_some_and(|f| f.k == FileKind::Bad);
    for id in read {
        state.damaged.shift_remove(id);
    }
    for id in unreadable {
        if set_aside(state, id) {
            continue;
        }
        let since = state.damaged.get(id).copied().unwrap_or(now).min(now);
        if now.saturating_sub(since) > give_up {
            state.files.insert(
                id.clone(),
                FileMeta {
                    d: String::new(),
                    k: FileKind::Bad,
                    s: None,
                    vv: None,
                    at: now,
                    b: None,
                },
            );
            state.damaged.shift_remove(id);
        } else {
            state.damaged.insert(id.clone(), since);
        }
    }
    state.damaged.retain(|id, _| present.contains(id));
    let pending: Vec<&String> = pending.iter().filter(|id| !set_aside(state, id)).collect();
    state.pending = pending.len() as u64;
    if pending.is_empty() {
        state.pending_since = None;
    } else {
        let before = state.pending_since.take().unwrap_or_default();
        state.pending_since = Some(
            pending
                .iter()
                .map(|id| {
                    (
                        (*id).clone(),
                        before.get(*id).copied().unwrap_or(now).min(now),
                    )
                })
                .collect(),
        );
    }
}

pub fn holds_back(state: &ScopeState, now: Millis, window: Millis) -> bool {
    !state.damaged.is_empty()
        || state
            .pending_since
            .as_ref()
            .is_some_and(|p| p.values().any(|at| now.saturating_sub(*at) <= window))
}

pub fn pull_settled(state: &ScopeState) -> bool {
    state.pending == 0
        && state.damaged.is_empty()
        && !state.files.values().any(|f| f.k == FileKind::Bad)
}

pub fn has_refused_files(state: &ScopeState) -> bool {
    !state.runtime.retry_at.is_empty()
}

#[cfg(test)]
#[path = "waits_tests.rs"]
mod tests;
