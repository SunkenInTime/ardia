use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use ui::report::identity::anonymous_identity;
use ui::report::state::{
    Created, FailedStage, FailureClass, Recorded, RecordingState, ReportView, TraceState,
    UploadState, failure_message, said_by,
};
use ui::report::{Attach, DEFAULT_ATTACH, ReportDraft, ReportKind};

pub const SAVED_DRAFT_DOC: &str = "report-draft.json";
pub const SAVED_DRAFT_MAX_BYTES: usize = 4 * 1024 * 1024;
const VERSION: u64 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct Restored {
    pub draft: ReportDraft,
    pub draft_dir: Option<PathBuf>,
    pub recording: RecordingState,
    pub trace: TraceState,
    pub upload: UploadState,
    pub identity: Option<String>,
}

pub struct SavedIdentity<'a> {
    pub id: &'a str,
    pub install: bool,
}

fn kind_value(kind: ReportKind) -> &'static str {
    kind.value()
}

fn kind_of(value: &str) -> Option<ReportKind> {
    [
        ReportKind::Bug,
        ReportKind::Slow,
        ReportKind::Idea,
        ReportKind::Other,
    ]
    .into_iter()
    .find(|kind| kind.value() == value)
}

fn stage_value(stage: FailedStage) -> &'static str {
    crate::report_telemetry::stage_name(stage)
}

fn stage_of(value: &str) -> Option<FailedStage> {
    [
        FailedStage::Create,
        FailedStage::Upload,
        FailedStage::Complete,
    ]
    .into_iter()
    .find(|stage| stage_value(*stage) == value)
}

fn class_of(value: &str) -> Option<FailureClass> {
    [
        FailureClass::Offline,
        FailureClass::Storage,
        FailureClass::Server,
        FailureClass::RateLimited,
        FailureClass::Expired,
        FailureClass::Rejected,
    ]
    .into_iter()
    .find(|class| crate::report_telemetry::class_name(*class) == value)
}

fn draft_json(draft: &ReportDraft) -> Value {
    json!({
        "kind": kind_value(draft.kind),
        "title": draft.title,
        "description": draft.description,
        "contact": draft.contact,
        "includePages": draft.include_pages,
        "trace": draft.trace,
        "attach": {
            "system": draft.attach.system,
            "errors": draft.attach.errors,
            "settings": draft.attach.settings,
            "page": draft.attach.page,
        },
        "watch": draft.watch,
    })
}

fn created_json(created: &Created) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), json!(created.id));
    out.insert("name".into(), json!(created.name));
    out.insert("token".into(), json!(created.token));
    out.insert("uploadUrls".into(), json!(created.upload_urls));
    out.insert("uploaded".into(), json!(created.uploaded));
    if !created.declared.is_empty() {
        out.insert("declared".into(), json!(created.declared));
    }
    if !created.asked.is_null() {
        out.insert("asked".into(), created.asked.clone());
    }
    Value::Object(out)
}

fn identity_json(identity: &SavedIdentity<'_>) -> Value {
    let shown = anonymous_identity(identity.id);
    json!({
        "id": identity.id,
        "kind": if identity.install { "install" } else { "one-time" },
        "name": shown.name,
        "avatar": { "colors": shown.colors, "angle": shown.angle },
    })
}

pub fn saved_draft_json(
    view: &ReportView,
    draft_dir: Option<&Path>,
    identity: Option<SavedIdentity<'_>>,
) -> Option<String> {
    if view.sent.is_some() || matches!(view.upload, UploadState::Sent(_)) {
        return None;
    }
    let recording = view.recording.recorded().map(|recorded| {
        json!({
            "phase": "ready",
            "path": recorded.path,
            "thumbnail": recorded.thumbnail,
            "seconds": recorded.seconds,
            "bytes": recorded.bytes,
            "includePages": recorded.include_pages,
        })
    });
    let trace = match &view.trace {
        TraceState::Ready {
            path,
            bytes,
            seconds,
        } => Some(json!({ "phase": "ready", "path": path, "bytes": bytes, "seconds": seconds })),
        _ => None,
    };
    let pending = match &view.upload {
        UploadState::Failed {
            stage,
            created,
            class,
            status,
            ..
        } => Some((
            json!({
                "stage": stage_value(*stage),
                "errorClass": crate::report_telemetry::class_name(*class),
                "status": status,
                "created": created.as_ref().map(created_json),
            }),
            created.is_some(),
        )),
        _ => None,
    };
    let draft = &view.draft;
    let blank = draft.title.trim().is_empty()
        && draft.description.trim().is_empty()
        && draft.contact.trim().is_empty();
    if blank && recording.is_none() && trace.is_none() && pending.is_none() {
        return None;
    }
    let identity = match (&pending, identity) {
        (Some((_, true)), Some(identity)) => identity_json(&identity),
        _ => Value::Null,
    };
    let mut doc = Map::new();
    doc.insert("draft".into(), draft_json(draft));
    doc.insert(
        "draftDir".into(),
        draft_dir.map_or(Value::Null, |dir| json!(dir.to_string_lossy())),
    );
    doc.insert("recording".into(), recording.unwrap_or(Value::Null));
    doc.insert("trace".into(), trace.unwrap_or(Value::Null));
    doc.insert(
        "pending".into(),
        pending.map_or(Value::Null, |(pending, _)| pending),
    );
    doc.insert("identity".into(), identity);
    doc.insert("version".into(), json!(VERSION));
    serde_json::to_string(&Value::Object(doc)).ok()
}

fn text(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn flag(value: Option<&Value>, fallback: bool) -> bool {
    value.and_then(Value::as_bool).unwrap_or(fallback)
}

fn draft_from(value: &Value) -> Option<ReportDraft> {
    let kind = kind_of(value.get("kind")?.as_str()?)?;
    let base = ReportDraft::default();
    let attach = value.get("attach").filter(|a| a.is_object());
    let attached = |key: &str, fallback: bool| flag(attach.and_then(|a| a.get(key)), fallback);
    Some(ReportDraft {
        kind,
        title: text(value.get("title")),
        description: text(value.get("description")),
        contact: text(value.get("contact")),
        include_pages: flag(value.get("includePages"), base.include_pages),
        trace: flag(value.get("trace"), base.trace),
        attach: Attach {
            system: attached("system", DEFAULT_ATTACH.system),
            errors: attached("errors", DEFAULT_ATTACH.errors),
            settings: attached("settings", DEFAULT_ATTACH.settings),
            page: attached("page", DEFAULT_ATTACH.page),
        },
        watch: flag(value.get("watch"), base.watch),
    })
}

fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn recording_from(value: Option<&Value>, exists: &dyn Fn(&str) -> bool) -> Option<Recorded> {
    let value = value.filter(|v| v.is_object())?;
    let path = value.get("path")?.as_str()?.to_owned();
    let seconds = number(value.get("seconds"))?;
    let bytes = number(value.get("bytes"))?;
    if !exists(&path) {
        return None;
    }
    let thumbnail = value
        .get("thumbnail")
        .and_then(Value::as_str)
        .filter(|t| exists(t))
        .map(str::to_owned);
    Some(Recorded {
        path,
        thumbnail,
        seconds,
        bytes: bytes.max(0.0) as u64,
        include_pages: flag(value.get("includePages"), false),
        picture_in_picture: false,
        withheld_windows: 0,
    })
}

fn trace_from(value: Option<&Value>, exists: &dyn Fn(&str) -> bool) -> Option<TraceState> {
    let value = value.filter(|v| v.is_object())?;
    let path = value.get("path")?.as_str()?.to_owned();
    let bytes = number(value.get("bytes"))?;
    let seconds = number(value.get("seconds"))?;
    exists(&path).then_some(TraceState::Ready {
        path,
        bytes: bytes.max(0.0) as u64,
        seconds,
    })
}

fn created_from(value: Option<&Value>) -> Option<Created> {
    let value = value.filter(|v| v.is_object())?;
    let id = value.get("id")?.as_str()?.to_owned();
    let token = value.get("token")?.as_str()?.to_owned();
    let urls = value.get("uploadUrls")?.as_object()?;
    let uploaded = value
        .get("uploaded")?
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    let upload_urls: BTreeMap<String, String> = urls
        .iter()
        .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
        .collect();
    let declared: BTreeMap<String, u64> = value
        .get("declared")
        .and_then(Value::as_object)
        .map(|d| {
            d.iter()
                .filter_map(|(k, v)| v.as_f64().map(|n| (k.clone(), n.max(0.0) as u64)))
                .collect()
        })
        .unwrap_or_default();
    Some(Created {
        id,
        name: value.get("name").and_then(Value::as_str).map(str::to_owned),
        token,
        upload_urls,
        uploaded,
        declared,
        asked: value.get("asked").cloned().unwrap_or_default(),
    })
}

fn pending_from(value: Option<&Value>) -> UploadState {
    let Some(value) = value.filter(|v| v.is_object()) else {
        return UploadState::Idle;
    };
    let stage = value
        .get("stage")
        .and_then(Value::as_str)
        .and_then(stage_of);
    let class = value
        .get("errorClass")
        .and_then(Value::as_str)
        .and_then(class_of);
    let (Some(stage), Some(class)) = (stage, class) else {
        return UploadState::Idle;
    };
    let status = number(value.get("status"))
        .unwrap_or(0.0)
        .clamp(0.0, f64::from(u16::MAX)) as u16;
    UploadState::Failed {
        stage,
        message: failure_message(class, status, &Value::Null),
        created: created_from(value.get("created")),
        class,
        status,
        attempts: 0,
    }
}

fn identity_from(value: Option<&Value>) -> Option<String> {
    let value = value.filter(|v| v.is_object())?;
    let kind = value.get("kind")?.as_str()?;
    if kind != "install" && kind != "one-time" {
        return None;
    }
    value.get("name")?.as_str()?;
    value.get("avatar").filter(|a| a.is_object())?;
    value.get("id")?.as_str().map(str::to_owned)
}

pub fn restored_draft(bytes: Option<&[u8]>, exists: &dyn Fn(&str) -> bool) -> Option<Restored> {
    let saved: Value = serde_json::from_slice(bytes?).ok()?;
    let saved = saved.as_object()?;
    match saved.get("version") {
        None => return None,
        Some(version) if version.as_u64() != Some(VERSION) => return None,
        Some(_) => {}
    }
    let draft = draft_from(saved.get("draft")?)?;
    let recording = recording_from(saved.get("recording"), exists);
    let trace = trace_from(saved.get("trace"), exists);
    let mut upload = pending_from(saved.get("pending"));
    if let UploadState::Failed {
        stage: FailedStage::Complete,
        created: Some(created),
        ..
    } = &mut upload
        && created.asked.is_null()
    {
        created.asked = said_by(&draft);
    }
    let identity = match &upload {
        UploadState::Failed {
            created: Some(_), ..
        } => identity_from(saved.get("identity")),
        _ => None,
    };
    Some(Restored {
        draft,
        draft_dir: saved
            .get("draftDir")
            .and_then(Value::as_str)
            .map(PathBuf::from),
        recording: recording.map_or(RecordingState::None, RecordingState::Ready),
        trace: trace.unwrap_or(TraceState::None),
        upload,
        identity,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view_with(title: &str) -> ReportView {
        let mut view = ReportView::default();
        view.draft.title = title.into();
        view
    }

    #[test]
    fn a_blank_draft_saves_nothing_and_a_sent_one_is_dropped() {
        assert_eq!(saved_draft_json(&ReportView::default(), None, None), None);
        let mut view = view_with("  ");
        view.draft.kind = ReportKind::Idea;
        assert_eq!(saved_draft_json(&view, None, None), None);
        let mut sent = view_with("Tabs vanish");
        sent.sent = Some(ui::report::state::SentReport {
            id: "r".into(),
            issue_url: None,
            issue_number: None,
            name: "n".into(),
            colors: Default::default(),
            angle: 0,
            watch_until: None,
            watch_turns_off: false,
        });
        assert_eq!(saved_draft_json(&sent, None, None), None);
    }

    #[test]
    fn the_old_apps_saved_draft_restores_with_its_recording_and_failed_upload() {
        let old = r#"{"draft":{"kind":"slow","title":"Scrolling stutters","description":"On long pages","contact":"","includePages":true,"trace":true,"attach":{"system":true,"errors":false,"settings":true,"page":true},"watch":true},"draftDir":"/tmp/drafts/a","recording":{"phase":"ready","path":"/tmp/drafts/a/recording.mp4","thumbnail":"/tmp/drafts/a/gone.png","seconds":12.5,"bytes":4096,"includePages":true},"trace":{"phase":"ready","path":"/tmp/drafts/a/missing.json.gz","bytes":9,"seconds":3},"pending":{"stage":"upload","errorClass":"offline","status":0,"created":{"id":"rep_1","name":"Brave Otter","token":"t","uploadUrls":{"recording.mp4":"https://up/1"},"uploaded":["report.json"]}},"identity":{"id":"11111111-2222-4333-8444-555555555555","kind":"install","name":"Brave Otter","avatar":{"colors":["a","b","c"],"angle":10}},"version":1}"#;
        let exists = |path: &str| path.ends_with("recording.mp4");
        let restored = restored_draft(Some(old.as_bytes()), &exists).expect("restores");
        assert_eq!(restored.draft.kind, ReportKind::Slow);
        assert_eq!(restored.draft.title, "Scrolling stutters");
        assert!(!restored.draft.attach.errors && restored.draft.attach.page);
        assert!(restored.draft.watch && restored.draft.trace);
        assert_eq!(restored.draft_dir, Some(PathBuf::from("/tmp/drafts/a")));
        let RecordingState::Ready(recorded) = &restored.recording else {
            panic!("the recording comes back: {:?}", restored.recording);
        };
        assert_eq!(recorded.thumbnail, None, "a missing thumbnail is dropped");
        assert_eq!(recorded.seconds, 12.5);
        assert_eq!(
            restored.trace,
            TraceState::None,
            "a missing trace is dropped"
        );
        let UploadState::Failed {
            stage,
            class,
            created,
            attempts,
            message,
            ..
        } = &restored.upload
        else {
            panic!("the failed upload comes back: {:?}", restored.upload);
        };
        assert_eq!(
            (*stage, *class, *attempts),
            (FailedStage::Upload, FailureClass::Offline, 0)
        );
        assert_eq!(
            message,
            &failure_message(FailureClass::Offline, 0, &Value::Null)
        );
        assert_eq!(created.as_ref().map(|c| c.id.as_str()), Some("rep_1"));
        assert_eq!(
            restored.identity.as_deref(),
            Some("11111111-2222-4333-8444-555555555555")
        );
    }

    #[test]
    fn what_the_port_saves_reads_back_in_the_old_shape() {
        let mut view = view_with("Crash on open");
        view.draft.description = "Every time".into();
        view.upload = UploadState::Failed {
            stage: FailedStage::Create,
            message: "x".into(),
            created: Some(Created {
                id: "rep_2".into(),
                token: "tok".into(),
                asked: json!({"title": "Crash on open"}),
                ..Created::default()
            }),
            class: FailureClass::Server,
            status: 503,
            attempts: 3,
        };
        let json = saved_draft_json(
            &view,
            Some(Path::new("/d/x")),
            Some(SavedIdentity {
                id: "one-time-id",
                install: false,
            }),
        )
        .expect("saved");
        let doc: Value = serde_json::from_str(&json).expect("json");
        assert_eq!(doc["version"], 1);
        assert_eq!(doc["draft"]["kind"], "bug");
        assert_eq!(doc["pending"]["errorClass"], "server");
        assert_eq!(doc["identity"]["kind"], "one-time");
        assert!(doc["identity"]["avatar"]["colors"].is_array());
        let back = restored_draft(Some(json.as_bytes()), &|_| true).expect("restores");
        assert_eq!(back.draft, view.draft);
        assert_eq!(back.identity.as_deref(), Some("one-time-id"));
        assert!(matches!(
            back.upload,
            UploadState::Failed { status: 503, created: Some(created), .. }
                if created.asked == json!({"title": "Crash on open"})
        ));
    }

    #[test]
    fn unknown_or_newer_documents_are_ignored() {
        let none = |_: &str| false;
        assert_eq!(restored_draft(None, &none), None);
        assert_eq!(restored_draft(Some(b"not json"), &none), None);
        assert_eq!(
            restored_draft(Some(br#"{"version":2,"draft":{"kind":"bug"}}"#), &none),
            None
        );
        assert_eq!(
            restored_draft(Some(br#"{"version":1,"draft":{"kind":"rant"}}"#), &none),
            None
        );
    }
}
