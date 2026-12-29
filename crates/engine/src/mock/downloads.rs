use serde_json::json;

use super::{MockBrowserEngine, MockState};
use crate::error::EngineResult;
use crate::events::EngineEvent;
use crate::reply::Reply;
use crate::types::{BrowsingDataKind, DownloadEvent};

impl MockBrowserEngine {
    pub(super) fn held_clear(&self, name: &str, answer: Reply<()>) -> Reply<()> {
        let kind = crate::mock_gate::HeldKind::service(name, "", "{}");
        self.gate.pass(kind, answer)
    }

    pub fn keep_data(&self, kinds: &[BrowsingDataKind]) {
        self.state.lock().kept_data = kinds.to_vec();
    }

    pub fn forget_downloads_then_refuse(&self, ids: &[&str]) {
        self.keep_data(&[BrowsingDataKind::History]);
        self.state.lock().forgotten_downloads = ids.iter().map(|id| (*id).to_owned()).collect();
    }

    pub(super) fn clear_ended_downloads(
        &self,
        dir: &str,
        kinds: &[BrowsingDataKind],
        since_ms: Option<f64>,
    ) {
        let kept = self.state.lock().kept_data.clone();
        if !kinds.contains(&BrowsingDataKind::Downloads)
            || kept.contains(&BrowsingDataKind::Downloads)
        {
            return;
        }
        let handler = |name: &str| self.services.read().get(name).cloned();
        let (Some(list), Some(command)) = (
            handler("ac_downloads_list"),
            handler("ac_downloads_command"),
        ) else {
            return;
        };
        let listed = list(dir, &json!({})).unwrap_or_default();
        for row in listed["downloads"].as_array().into_iter().flatten() {
            let started = row["startTime"].as_f64().unwrap_or_default();
            let kept = row["state"] == "downloading"
                || row["offTheRecord"] == true
                || since_ms.is_some_and(|at| started < at);
            let only = self.state.lock().forgotten_downloads.clone();
            let asked = |id: &&str| !kept && (only.is_empty() || only.iter().any(|one| one == id));
            let Some(id) = row["id"].as_str().filter(asked) else {
                continue;
            };
            if command(dir, &json!({ "command": "remove", "id": id })).is_ok() {
                self.emit(EngineEvent::Download(DownloadEvent::Removed {
                    profile: Some(dir.to_owned()),
                    id: id.to_owned(),
                    off_the_record: false,
                }));
            }
        }
    }
}

impl MockState {
    pub(super) fn answer_clear(&self, kinds: &[BrowsingDataKind]) -> EngineResult<()> {
        let ok = !kinds.iter().any(|kind| self.kept_data.contains(kind));
        crate::wire_engine::acknowledged("clearBrowsingData", &json!({ "ok": ok }))
    }
}
