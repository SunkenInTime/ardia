use state::DataDir;
use state::launch_rescue::GuardNote;
use state::persistence::Limits;

const FACTS: &str = "launch-guard.json";

pub(super) const RECORDS_FAILED_STARTS: bool = true;

pub(crate) fn note(dir: &DataDir) -> Option<GuardNote> {
    let facts = dir.read_json(FACTS, Limits::DOCUMENT).ok()??;
    GuardNote::from_facts(&facts)
}

#[cfg(test)]
mod tests;
