use serde_json::{Map, Value, json};
use ui::report::state::{FailedStage, FailureClass, RecordingState, ReportSource, RestartReason};

pub const REPORT_SHEET_OPENED_EVENT: &str = "report_sheet_opened";
pub const REPORT_FAILED_EVENT: &str = "report_failed";
pub const SENDS_REPORT_FILES: bool = true;

pub fn stage_name(stage: FailedStage) -> &'static str {
    match stage {
        FailedStage::Create => "create",
        FailedStage::Upload => "upload",
        FailedStage::Complete => "complete",
    }
}

pub fn class_name(class: FailureClass) -> &'static str {
    match class {
        FailureClass::Offline => "offline",
        FailureClass::Storage => "storage",
        FailureClass::Server => "server",
        FailureClass::RateLimited => "rate_limited",
        FailureClass::Expired => "expired",
        FailureClass::Rejected => "rejected",
    }
}

pub fn restart_reason_name(reason: Option<RestartReason>) -> &'static str {
    match reason {
        Some(RestartReason::Expired) => "expired",
        Some(RestartReason::Rejected) => "rejected",
        Some(RestartReason::FilesChanged) => "filesChanged",
        Some(RestartReason::ReportChanged) => "reportChanged",
        None => "none",
    }
}

pub fn sheet_opened_properties(
    source: ReportSource,
    restored_draft: bool,
    restored_recording: bool,
) -> Map<String, Value> {
    let mut props = Map::new();
    props.insert("source".into(), json!(source.value()));
    props.insert("restored_draft".into(), json!(restored_draft));
    props.insert("restored_recording".into(), json!(restored_recording));
    props
}

pub fn recording_properties(recording: &RecordingState, props: &mut Map<String, Value>) {
    let ready = match recording {
        RecordingState::Ready(recorded) => Some(recorded),
        _ => None,
    };
    props.insert(
        "recording_pip".into(),
        json!(ready.is_some_and(|recorded| recorded.picture_in_picture)),
    );
    props.insert(
        "recording_withheld_windows".into(),
        json!(ready.map_or(0, |recorded| recorded.withheld_windows)),
    );
}

pub struct Failure {
    pub stage: FailedStage,
    pub class: FailureClass,
    pub status: u16,
    pub attempts: u32,
}

pub fn failed_properties(
    failure: &Failure,
    kind: &str,
    resumed: bool,
    restart: Option<RestartReason>,
    attachments: usize,
) -> Map<String, Value> {
    let mut props = Map::new();
    props.insert("stage".into(), json!(stage_name(failure.stage)));
    props.insert("kind".into(), json!(kind));
    props.insert("error_class".into(), json!(class_name(failure.class)));
    props.insert("status".into(), json!(failure.status));
    props.insert("attempts".into(), json!(failure.attempts));
    props.insert("resumed".into(), json!(resumed));
    props.insert("restarted".into(), json!(restart.is_some()));
    props.insert("restart_reason".into(), json!(restart_reason_name(restart)));
    props.insert("attachments".into(), json!(attachments));
    props.insert("sends_files".into(), json!(SENDS_REPORT_FILES));
    props
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui::report::state::Recorded;

    #[test]
    fn a_failure_reports_the_old_apps_stage_and_class_names() {
        let props = failed_properties(
            &Failure {
                stage: FailedStage::Upload,
                class: FailureClass::RateLimited,
                status: 429,
                attempts: 3,
            },
            "bug",
            true,
            Some(RestartReason::FilesChanged),
            2,
        );
        assert_eq!(props["stage"], json!("upload"));
        assert_eq!(props["error_class"], json!("rate_limited"));
        assert_eq!(props["status"], json!(429));
        assert_eq!(props["attempts"], json!(3));
        assert_eq!(props["restarted"], json!(true));
        assert_eq!(props["restart_reason"], json!("filesChanged"));
        assert_eq!(props["sends_files"], json!(true));
        let mut keys: Vec<&str> = props.keys().map(String::as_str).collect();
        keys.sort_unstable();
        let old: Vec<&str> = telemetry::schema::old_events()[REPORT_FAILED_EVENT]
            .fields
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, old);
    }

    #[test]
    fn only_a_ready_recording_reports_picture_in_picture_and_withheld_windows() {
        let mut props = Map::new();
        recording_properties(&RecordingState::None, &mut props);
        assert_eq!(props["recording_pip"], json!(false));
        assert_eq!(props["recording_withheld_windows"], json!(0));
        recording_properties(
            &RecordingState::Ready(Recorded {
                path: "/tmp/r.mp4".into(),
                thumbnail: None,
                seconds: 1.0,
                bytes: 1,
                include_pages: false,
                picture_in_picture: true,
                withheld_windows: 2,
            }),
            &mut props,
        );
        assert_eq!(props["recording_pip"], json!(true));
        assert_eq!(props["recording_withheld_windows"], json!(2));
    }

    #[test]
    fn the_sheet_opened_event_has_the_old_key_set() {
        let mut keys: Vec<String> = sheet_opened_properties(ReportSource::Menu, false, false)
            .keys()
            .cloned()
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            telemetry::schema::old_events()[REPORT_SHEET_OPENED_EVENT].fields
        );
    }

    #[test]
    fn the_sheet_opened_event_names_where_it_was_opened_from() {
        assert_eq!(
            sheet_opened_properties(ReportSource::CheckIn, true, false)["source"],
            json!("check_in")
        );
        assert_eq!(
            sheet_opened_properties(ReportSource::Menu, false, false)["source"],
            json!("menu")
        );
    }
}
