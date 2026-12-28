use std::collections::{HashMap, HashSet};

use ardia_state::ProfileId;

use crate::import_readers::arc_extras::{Destination, LeftBehind};

pub struct ArcHomes<'a> {
    pub spaces: &'a HashMap<String, ProfileId>,
    pub named: &'a dyn Fn(&str) -> Option<ProfileId>,
    pub fallback: ProfileId,
    pub picked: Option<HashSet<&'a str>>,
}

impl ArcHomes<'_> {
    pub(super) fn cleared(&self, known_space: Option<&str>) -> bool {
        known_space
            .zip(self.picked.as_ref())
            .is_some_and(|(id, picked)| !picked.contains(id))
    }

    pub(super) fn cleared_target(&self, to: &Destination) -> bool {
        self.cleared(to.space_name.as_ref().and(to.space_id.as_deref()))
    }

    pub(super) fn missed(&self, left_behind: &LeftBehind) -> usize {
        let missed = |(space, _): &(&Option<String>, &usize)| !self.cleared(space.as_deref());
        left_behind.iter().filter(missed).map(|(_, n)| n).sum()
    }
}

pub(super) fn home_of(
    space_id: Option<&str>,
    space_name: Option<&str>,
    homes: &ArcHomes<'_>,
) -> Option<ProfileId> {
    space_id
        .and_then(|id| homes.spaces.get(id).cloned())
        .or_else(|| space_name.and_then(|n| (homes.named)(n)))
}
