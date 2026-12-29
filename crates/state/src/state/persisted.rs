use crate::closed::ParkedPins;
use crate::ids::ProfileId;
use crate::json::Fields;
use crate::profiles::ProfileDataToDelete;
use indexmap::IndexMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Persisted {
    pub orphaned_profile_data: Vec<String>,
    pub data_to_delete: Vec<ProfileDataToDelete>,
    pub deletions_wait: bool,
    pub parked_pins: IndexMap<ProfileId, ParkedPins>,
    pub pin_choices: Fields,
    pub pin_sync: Fields,
    pub top_apps_merged: String,
    pub extra: Fields,
    pub row_tables: bool,
}
