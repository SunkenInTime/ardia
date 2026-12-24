use ardia_state::DataDir;
use ardia_state::launch_rescue::GuardNote;

pub(crate) fn note(_: &DataDir) -> Option<GuardNote> {
    None
}
