use ardia_state::sync_engine::scope::note_saved_waits;

use super::*;

impl Live<'_> {
    pub(crate) fn every_state<'a>(
        &'a mut self,
        scopes: &'a mut Scopes,
    ) -> impl Iterator<Item = (&'a str, &'a mut ScopeState)> {
        let one = match self {
            Live::State(name, state) => Some((&**name, &mut **state)),
            Live::None | Live::Named(_) => None,
        };
        let all = scopes
            .iter_mut()
            .map(|(name, state)| (name.as_str(), state));
        all.chain(one)
    }
}

pub(super) fn note_saved(head: &Head, scopes: &mut Scopes, live: &mut Live<'_>) {
    note_saved_waits(&head.scopes, live.every_state(scopes));
}

fn saved_as<'a>(saved: &'a Scopes, name: &str, live: &ScopeState) -> Option<&'a ScopeState> {
    let state = saved.get(name)?;
    (sgen_of(state) == sgen_of(live)).then_some(state)
}

pub fn unsaved_clock_moves(
    saved: &Scopes,
    live: &Scopes,
    written: &[String],
) -> Vec<(String, ScopeState)> {
    live.iter()
        .filter(|(name, _)| !written.contains(name))
        .filter_map(|(name, live)| {
            let moved = saved_as(saved, name, live)?.with_unsaved_moves_of(live)?;
            Some((name.clone(), moved))
        })
        .collect()
}

pub fn note_clock_moves_saved(saved: &Scopes, live: &mut Scopes) {
    for (name, live) in live {
        if saved_as(saved, name, live).is_some() {
            live.note_clock_moves_saved();
        }
    }
}

pub(super) fn clock_entries(head: &Head, scopes: &Scopes, written: &[String]) -> Vec<Entry> {
    let moves = unsaved_clock_moves(&head.scopes, scopes, written).into_iter();
    moves
        .filter_map(|(name, moved)| {
            let sgen = head.sgens.get(&name)?;
            Some(Entry::delta(&name, sgen, &moved, &Owed::default()))
        })
        .collect()
}

pub fn replay_edits(base: &SyncDoc, mine: &SyncDoc, theirs: &SyncDoc) -> SyncDoc {
    let mut out = theirs.clone();
    merge_map(&base.types, &mine.types, &mut out.types);
    merge_links(base, mine, &mut out);
    merge_fields(&base.extra, &mine.extra, &mut out.extra);
    if mine.folder != base.folder {
        out.folder = mine.folder.clone();
    }
    if mine.setup_at != base.setup_at {
        out.setup_at = mine.setup_at;
    }
    out
}
