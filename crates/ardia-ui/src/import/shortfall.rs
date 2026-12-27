use super::kind_look;
use crate::host_data::{ImportProgress, ImportStage, StageState};

pub const CANCELLED: &str = "Cancelled";

#[derive(Debug, Default, PartialEq)]
pub struct Shortfall {
    pub failed: Vec<String>,
    pub note: Option<String>,
}

fn came_over(stage: &ImportStage) -> bool {
    stage.done > 0 && stage.key != "extensions"
}

pub fn shortfall(progress: &ImportProgress) -> Option<Shortfall> {
    let mut failed: Vec<String> = progress
        .stages
        .iter()
        .filter(|stage| matches!(stage.state, StageState::Failed(_)))
        .map(|stage| {
            let kind = kind_look(&stage.key).0;
            if came_over(stage) {
                format!("{kind}: only part was imported")
            } else {
                format!("{kind} import failed")
            }
        })
        .collect();
    if failed.is_empty() {
        failed.extend(progress.error.clone());
    }
    let note = (!progress.notes.is_empty()).then(|| progress.notes.join(" "));
    (!failed.is_empty() || note.is_some()).then_some(Shortfall { failed, note })
}
