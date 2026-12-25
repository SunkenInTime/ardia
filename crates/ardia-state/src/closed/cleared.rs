use super::ClosedTab;
use crate::groups::TabGroup;
use crate::ids::{EntryId, ProfileId, TabId, WindowId};
use crate::model::Millis;
use crate::splits::SplitView;

#[derive(Clone, Debug, PartialEq)]
pub struct ClearedTabs {
    pub window_id: WindowId,
    pub profile_id: ProfileId,
    pub entries: Vec<ClosedTab>,
    pub closed_entry_ids: Vec<EntryId>,
    pub tab_order: Vec<TabId>,
    pub groups: Vec<TabGroup>,
    pub splits: Vec<SplitView>,
    pub selected: Option<TabId>,
    pub replacement: Option<TabId>,
    pub fingerprint: u64,
    pub cleared_at: Millis,
}
