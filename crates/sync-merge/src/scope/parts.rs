use std::cmp::Ordering;

use super::*;

pub const PART_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Place {
    Snapshot {
        vv: BTreeMap<String, u64>,
        total: u128,
        at: Millis,
        device: String,
    },
    Log {
        device: String,
        seq: u64,
    },
}

impl Place {
    fn of(file: &SyncFile) -> Place {
        match file {
            SyncFile::Snapshot(file) => Place::Snapshot {
                vv: file.vv.clone(),
                total: file.vv.values().map(|seq| u128::from(*seq)).sum(),
                at: file.at,
                device: file.device.clone(),
            },
            SyncFile::Log(file) => Place::Log {
                device: file.device.clone(),
                seq: file.seq,
            },
        }
    }

    pub(super) fn is_merged(&self, state: &ScopeState) -> bool {
        match self {
            Place::Snapshot { vv, .. } => dominates(&state.vv, vv),
            Place::Log { device, seq } => is_applied(state, (device, *seq)),
        }
    }
}

fn merge_order(a: (&str, &Place), b: (&str, &Place)) -> Ordering {
    match (a.1, b.1) {
        (
            Place::Snapshot {
                total, at, device, ..
            },
            Place::Snapshot {
                total: other_total,
                at: other_at,
                device: other_device,
                ..
            },
        ) => total
            .cmp(other_total)
            .then(at.cmp(other_at))
            .then_with(|| utf16_order(device, other_device))
            .then_with(|| utf16_order(a.0, b.0)),
        (Place::Snapshot { .. }, Place::Log { .. }) => Ordering::Less,
        (Place::Log { .. }, Place::Snapshot { .. }) => Ordering::Greater,
        (Place::Log { .. }, Place::Log { .. }) => Ordering::Equal,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    id: String,
    bytes: u64,
    place: Option<Place>,
}

impl Outline {
    pub fn of(id: String, payload: &str) -> Outline {
        Outline {
            id,
            bytes: payload.len() as u64,
            place: parse_sync_file(payload).as_ref().map(Place::of),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn place(&self) -> Option<&Place> {
        self.place.as_ref()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overview {
    pub listing: Listing,
    pub too_much_at_once: Vec<Outline>,
}

impl Overview {
    pub fn whole(listing: Listing) -> Overview {
        Overview {
            listing,
            too_much_at_once: Vec::new(),
        }
    }
}

fn parts(files: Vec<(Outline, Place)>, most: u64) -> Vec<Vec<String>> {
    let mut parts: Vec<Vec<String>> = Vec::new();
    let mut room = 0;
    for (file, _) in files {
        match parts.last_mut() {
            Some(part) if file.bytes <= room => part.push(file.id),
            _ => {
                parts.push(vec![file.id]);
                room = most;
            }
        }
        room = room.saturating_sub(file.bytes);
    }
    parts
}

#[derive(Default)]
pub(super) struct Merged {
    pub(super) changed: IndexSet<String>,
    pub(super) read: Vec<String>,
    pub(super) unreadable: Vec<String>,
    pub(super) pending: Vec<String>,
    pub(super) present: HashSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Missing {
    EndsTheRound,
    IsPending,
}

pub(super) fn merge_all(
    state: &mut ScopeState,
    clock: &mut Clock,
    transport: &dyn Transport,
    scope: &str,
    overview: Overview,
    missing: Missing,
) -> Result<Merged, TransportError> {
    let Overview {
        listing,
        too_much_at_once,
    } = overview;
    let mut merged = Merged {
        unreadable: listing.damaged.into_iter().map(|(id, _)| id).collect(),
        pending: listing.pending,
        present: listing.present.into_iter().collect(),
        ..Merged::default()
    };
    let mut parsed = Vec::new();
    for (id, payload) in listing.files {
        match parse_sync_file(&payload) {
            Some(file) => parsed.push((id, Place::of(&file), file, utf16_len(&payload))),
            None => merged.unreadable.push(id),
        }
    }
    parsed.sort_by(|a, b| merge_order((&a.0, &a.1), (&b.0, &b.1)));
    for (id, _, file, bytes) in parsed {
        ingest(state, &id, &file, bytes, clock, &mut merged.changed);
        merged.read.push(id);
    }
    let mut outlined = Vec::new();
    for file in too_much_at_once {
        match file.place.clone() {
            Some(place) => outlined.push((file, place)),
            None => merged.unreadable.push(file.id),
        }
    }
    outlined.sort_by(|a, b| merge_order((&a.0.id, &a.1), (&b.0.id, &b.1)));
    for part in parts(outlined, transport.part_bytes()) {
        let files = transport.read_files(scope, &part)?;
        let mut files: HashMap<String, String> = files.into_iter().collect();
        for id in part {
            let payload = files.remove(&id).unwrap_or_default();
            let Some(file) = parse_sync_file(&payload) else {
                if missing == Missing::EndsTheRound {
                    return Err(TransportError::Cancelled);
                }
                merged.pending.push(id);
                continue;
            };
            let bytes = utf16_len(&payload);
            drop(payload);
            ingest(state, &id, &file, bytes, clock, &mut merged.changed);
            merged.read.push(id);
        }
    }
    Ok(merged)
}

#[cfg(test)]
#[path = "parts_tests.rs"]
pub(super) mod tests;
