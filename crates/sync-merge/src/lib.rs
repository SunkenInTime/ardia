#[cfg(verus_only)]
mod verus_specs;

pub mod apply_batches;
pub mod canon;
pub mod clocks;
pub mod hlc;
pub mod json;
pub mod order;
mod outgoing;
mod rest;
pub mod scope;
#[cfg(any(test, feature = "test-hooks"))]
pub mod test_clock;
pub mod title_rest;

pub use canon::{canonical, js_json};
pub use hlc::{Clock, Hlc, MOST_CLOCK_LEAD, format_hlc, hlc_wall};
pub use indexmap::{IndexMap, IndexSet};
pub use order::{assign_positions, folder_children};
pub use scope::{
    Adapter, ApplyRecords, CycleResult, ExtractContext, Extraction, FileKind, FileMeta, Listing,
    LogFile, Op, RecoveryRead, ScopeOptions, ScopeState, SnapshotFile, SyncFile, SyncRecord,
    SyncScopeArgs, Transport, TransportError, compact, flush, has_refused_files, parse_sync_file,
    pull, pull_settled, recover_removed_outgoing, restore_journal, sync_scope,
};
pub use sync_core;

pub type Millis = i64;

pub fn now_ms() -> Millis {
    #[cfg(any(test, feature = "test-hooks"))]
    if let Some(at) = test_clock::step() {
        return at;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| {
            Millis::try_from(d.as_millis()).unwrap_or(Millis::MAX)
        })
}
