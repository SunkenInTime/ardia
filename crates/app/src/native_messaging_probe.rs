use parking_lot::Mutex;
use serde_json::{Map, Value, json};

const MAX_COUNTED: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Probe {
    pub found: usize,
    pub registered: usize,
    pub kept_theirs: usize,
    pub missing: usize,
    pub unusable: usize,
}

impl Probe {
    pub fn props(&self) -> Map<String, Value> {
        let count = |n: usize| json!(n.min(MAX_COUNTED));
        Map::from_iter([
            ("native_messaging_hosts".to_owned(), count(self.found)),
            (
                "native_messaging_registered".to_owned(),
                count(self.registered),
            ),
            (
                "native_messaging_kept_theirs".to_owned(),
                count(self.kept_theirs),
            ),
            ("native_messaging_missing".to_owned(), count(self.missing)),
            ("native_messaging_unusable".to_owned(), count(self.unusable)),
        ])
    }
}

pub(crate) static LAUNCH_PROBE: Mutex<Option<Probe>> = Mutex::new(None);

pub fn launch_props() -> Map<String, Value> {
    props_of(*LAUNCH_PROBE.lock())
}

fn props_of(probe: Option<Probe>) -> Map<String, Value> {
    probe.map(|probe| probe.props()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_reports_host_counts_only_once_a_sync_has_run() {
        assert!(props_of(None).is_empty());
        let synced = props_of(Some(Probe::default()));
        assert_eq!(synced.len(), 5);
        assert!(synced.values().all(|count| *count == 0));
    }
}
