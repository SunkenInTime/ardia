use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Map, json};

use super::rows::Pane;

pub const SETTINGS_SECTION_OPENED_EVENT: &str = "settings_section_opened";
const OPEN_CLAIM: Duration = Duration::from_secs(5);
const MAX_OPEN: Duration = Duration::from_secs(60);

static OPEN_ASKED: Mutex<Option<Instant>> = Mutex::new(None);

pub fn note_open_asked() {
    if let Ok(mut asked) = OPEN_ASKED.lock() {
        *asked = Some(Instant::now());
    }
}

pub fn claim_open_asked() -> Option<Instant> {
    let asked = OPEN_ASKED.lock().ok()?.take()?;
    (asked.elapsed() < OPEN_CLAIM).then_some(asked)
}

pub fn section_id(pane: Pane) -> &'static str {
    match pane {
        Pane::General => "general",
        Pane::Profiles => "profiles",
        Pane::Tabs => "tabs",
        Pane::Appearance => "appearance",
        Pane::Automations => "automations",
        Pane::Plugins => "plugins",
        Pane::Shortcuts => "shortcuts",
        Pane::Advanced => "advanced",
    }
}

pub fn section_properties(pane: Pane, open: Option<Duration>) -> Map<String, serde_json::Value> {
    let mut props = Map::new();
    props.insert("section".into(), json!(section_id(pane)));
    if let Some(open) = open.filter(|open| *open < MAX_OPEN) {
        props.insert("open_ms".into(), json!(open.as_millis() as u64));
    }
    props
}

#[derive(Debug, Default)]
pub struct SectionsSeen {
    shown: Option<Pane>,
    opened_at: Option<Instant>,
    tracked: bool,
}

impl SectionsSeen {
    pub fn new(opened_at: Option<Instant>) -> Self {
        SectionsSeen {
            shown: None,
            opened_at,
            tracked: false,
        }
    }

    pub fn shown(&mut self, pane: Pane) -> Option<Map<String, serde_json::Value>> {
        if self.shown == Some(pane) {
            return None;
        }
        self.shown = Some(pane);
        let since = if self.tracked {
            None
        } else {
            self.opened_at.take()
        };
        self.tracked = true;
        Some(section_properties(pane, since.map(|at| at.elapsed())))
    }

    pub fn track(&mut self, pane: Pane) {
        if let Some(props) = self.shown(pane) {
            telemetry::capture(SETTINGS_SECTION_OPENED_EVENT, props);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pane_is_sent_by_the_old_apps_section_name() {
        let ids: Vec<&str> = Pane::ALL.iter().map(|pane| section_id(*pane)).collect();
        assert_eq!(
            ids,
            [
                "general",
                "profiles",
                "tabs",
                "appearance",
                "automations",
                "plugins",
                "shortcuts",
                "advanced"
            ]
        );
    }

    #[test]
    fn only_the_first_section_after_an_open_carries_its_open_time() {
        let mut seen = SectionsSeen::new(Some(Instant::now()));
        let first = seen.shown(Pane::Tabs).expect("first section");
        assert_eq!(first["section"], json!("tabs"));
        assert!(first.contains_key("open_ms"));
        assert!(seen.shown(Pane::Tabs).is_none());
        let second = seen.shown(Pane::Advanced).expect("second section");
        assert!(!second.contains_key("open_ms"));
        let back = seen.shown(Pane::Tabs).expect("back to tabs");
        assert!(!back.contains_key("open_ms"));
    }

    #[test]
    fn an_open_time_over_a_minute_is_left_out() {
        let props = section_properties(Pane::General, Some(Duration::from_secs(61)));
        assert!(!props.contains_key("open_ms"));
        let props = section_properties(Pane::General, Some(Duration::from_millis(250)));
        assert_eq!(props["open_ms"], json!(250));
    }

    #[test]
    fn an_open_request_is_claimed_once() {
        note_open_asked();
        assert!(claim_open_asked().is_some());
        assert!(claim_open_asked().is_none());
    }
}
