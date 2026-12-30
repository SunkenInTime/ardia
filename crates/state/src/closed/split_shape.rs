use crate::ids::{GroupId, SplitId, TabId, WindowId};
use crate::model::Orientation;
use crate::split_origins::{OriginGroup, PaneOrigins, deserialize_origins};
use crate::splits::{SplitSlot, SplitView};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplitShape {
    pub orientation: Orientation,
    #[serde(deserialize_with = "slot_list", serialize_with = "slot_values")]
    pub slots: Vec<SplitSlot>,
    #[serde(
        default,
        skip_serializing_if = "PaneOrigins::is_empty",
        deserialize_with = "deserialize_origins"
    )]
    pub origins: PaneOrigins,
}

fn slot_list<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<SplitSlot>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    crate::splits::slots_from_disk(Some(&value))
        .ok_or_else(|| serde::de::Error::custom("bad split slots"))
}

fn slot_values<S: serde::Serializer>(
    slots: &[SplitSlot],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    Value::Array(slots.iter().map(SplitSlot::to_value).collect()).serialize(serializer)
}

pub(super) fn split_shapes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<SplitShape>>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let Some(list) = value.as_array() else {
        return Ok(None);
    };
    Ok(Some(
        list.iter()
            .filter_map(|v| SplitShape::deserialize(v).ok())
            .collect(),
    ))
}

impl SplitShape {
    pub fn of(view: &SplitView) -> Self {
        let mut origins = view.origins.clone();
        for (pane, origin) in &mut origins {
            if origin.pin.is_some() || origin.groups.iter().any(|g| g.pinned) {
                origin.pin_key.get_or_insert_with(|| pane.to_string());
            }
        }
        SplitShape {
            orientation: view.orientation,
            slots: view.slots.clone(),
            origins,
        }
    }

    pub fn into_view(self, id: SplitId, window: WindowId) -> SplitView {
        SplitView {
            origins: self.origins,
            ..SplitView::new(id, window, self.orientation, self.slots)
        }
    }

    pub(crate) fn restore(
        self,
        id: SplitId,
        window: WindowId,
        tab: impl Fn(&TabId) -> Option<TabId>,
        group: impl Fn(&OriginGroup) -> Option<GroupId>,
        taken: impl Fn(&TabId) -> bool,
    ) -> Option<SplitView> {
        let mut shape = self.remap(tab)?;
        let mut seen = std::collections::HashSet::new();
        for pane in shape.slots.iter().flat_map(SplitSlot::tab_ids) {
            if taken(pane) || !seen.insert(pane) {
                return None;
            }
        }
        if seen.len() < 2 {
            return None;
        }
        for origin in shape.origins.values_mut().flat_map(|o| &mut o.groups) {
            if let Some(id) = group(origin) {
                origin.id = id;
            }
        }
        Some(shape.into_view(id, window).normalized())
    }

    pub(crate) fn remap(mut self, tab: impl Fn(&TabId) -> Option<TabId>) -> Option<Self> {
        let mut origins = PaneOrigins::new();
        for slot in &mut self.slots {
            let panes = match slot {
                SplitSlot::Pane { tab_id, .. } => std::slice::from_mut(tab_id),
                SplitSlot::Stack { stack, .. } => stack.as_mut_slice(),
            };
            for pane in panes {
                let next = tab(pane)?;
                if let Some(mut origin) = self.origins.shift_remove(pane) {
                    origin.before = origin.before.as_ref().and_then(&tab);
                    origin.after = origin.after.as_ref().and_then(&tab);
                    for group in &mut origin.groups {
                        group.pinned_opener_id = group.pinned_opener_id.as_ref().and_then(&tab);
                    }
                    origins.insert(next.clone(), origin);
                }
                *pane = next;
            }
        }
        self.origins = origins;
        Some(self)
    }
}
