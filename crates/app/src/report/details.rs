use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use state::BrowserState;
use state::windows::WindowKind;
use ui::report::state::{RestartReason, restart_reason};
use ui::report::{PayloadContext, ReportFile};

use super::{ReportHub, ReportView, UploadState, build_payload};

pub(super) type EngineVersionReader = Arc<dyn Fn() -> Option<String> + Send + Sync>;

#[derive(Default)]
pub(super) struct Details {
    engine_reader: Mutex<Option<EngineVersionReader>>,
    engine: Mutex<Option<String>>,
    read: Mutex<Option<Read>>,
    sending: Mutex<Option<Value>>,
}

#[derive(Clone)]
struct Read {
    system: Map<String, Value>,
    settings: Option<Map<String, Value>>,
}

impl Details {
    pub(super) fn read_engine_with(&self, reader: EngineVersionReader) {
        *self.engine_reader.lock() = Some(reader);
    }

    fn read_engine(&self) {
        let reader = self.engine_reader.lock().clone();
        if let Some(version) = reader.and_then(|read| read()).filter(|v| !v.is_empty()) {
            *self.engine.lock() = Some(version);
        }
    }

    pub(super) fn keep_sending(&self, body: Option<Value>) {
        *self.sending.lock() = body;
    }
}

impl ReportHub {
    pub fn preview_payload(&self) -> String {
        let view = self.view();
        let sending = view
            .upload
            .busy()
            .then(|| self.details.sending.lock().clone())
            .flatten();
        let body = sending.unwrap_or_else(|| {
            let id = self
                .identity
                .lock()
                .clone()
                .unwrap_or_else(|| "<anonymous id, made when you send>".into());
            let (context, _) = self.context_to_send(&view, &view.upload, &id, self.files());
            build_payload(&view.draft, &context)
        });
        serde_json::to_string_pretty(&body).unwrap_or_default()
    }

    pub(super) fn context_to_send(
        &self,
        view: &ReportView,
        upload: &UploadState,
        install_id: &str,
        files: Vec<ReportFile>,
    ) -> (PayloadContext, Option<RestartReason>) {
        let context = self.context(view, upload, install_id, files.clone());
        let payload = build_payload(&view.draft, &context);
        match restart_reason(upload, &files, &view.draft, &payload) {
            None => (context, None),
            restart => (
                self.context(view, &UploadState::Idle, install_id, files),
                restart,
            ),
        }
    }

    pub(super) fn read_details(&self) {
        self.details.read_engine();
        let read = self.details_now();
        *self.details.read.lock() = Some(read);
    }

    fn details_now(&self) -> Read {
        let engine = self.details.engine.lock().clone();
        let state = self.store.as_ref().map(|store| store.snapshot());
        Read {
            system: system(state.as_deref(), engine),
            settings: state.map(|state| crate::telemetry_snapshot::settings_props(&state.settings)),
        }
    }

    pub(super) fn add_details(
        &self,
        view: &ReportView,
        upload: &UploadState,
        diagnostics: &mut Map<String, Value>,
    ) {
        let asked = match upload {
            UploadState::Failed {
                created: Some(created),
                ..
            } => Some(&created.asked),
            _ => None,
        };
        if asked.is_some_and(|asked| asked.get("diagnostics").is_none()) {
            return;
        }
        let posted = asked.map(|asked| &asked["diagnostics"]);
        let read = self.details.read.lock().clone();
        let read = read.unwrap_or_else(|| self.details_now());
        let mut add = |key: &str, now: Map<String, Value>| {
            let kept = posted.and_then(|posted| posted.get(key)).cloned();
            diagnostics.insert(key.into(), kept.unwrap_or(Value::Object(now)));
        };
        if view.draft.attach.system {
            add("system", read.system);
        }
        if view.draft.attach.settings
            && let Some(settings) = read.settings
        {
            add("settings", settings);
        }
    }
}

fn os_version_key(os: &str) -> &str {
    match os {
        "windows" => "windows_os",
        other => other,
    }
}

fn system(state: Option<&BrowserState>, engine: Option<String>) -> Map<String, Value> {
    let os = std::env::consts::OS;
    let mut system = crate::telemetry_events::hardware_props();
    system.retain(|_, value| !value.is_null());
    let known = [
        (
            "app",
            Some(json!(format!(
                "Ardia {}",
                crate::cli::current_app_version()
            ))),
        ),
        ("engine", engine.map(|v| json!(format!("Chromium {v}")))),
        ("os", Some(json!(os))),
        (
            os_version_key(os),
            crate::telemetry::os_version().map(Value::from),
        ),
        ("arch", Some(json!(std::env::consts::ARCH))),
        ("model", crate::telemetry::model().map(Value::from)),
        ("memory_gb", crate::telemetry::memory_gb().map(Value::from)),
        ("locale", ui::i18n::system_tag().map(Value::from)),
    ];
    for (key, value) in known {
        if let Some(value) = value {
            system.insert(key.into(), value);
        }
    }
    if let Some(state) = state {
        let private = state
            .windows
            .values()
            .filter(|w| w.kind == WindowKind::Incognito)
            .count();
        let with_tabs = state.windows.values().filter(|w| w.kind.has_tabs()).count();
        let profiles = state.profile_order.iter().filter(|p| !p.is_incognito());
        system.insert("windows".into(), json!(with_tabs - private));
        system.insert("private_windows".into(), json!(private));
        system.insert("tabs".into(), json!(state.tabs.len()));
        system.insert("profiles".into(), json!(profiles.count()));
    }
    system
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use state::ids::IdGen;
    use state::{Action, NewTab, WindowId};
    use ui::report::sheet::attached_rows;
    use ui::report::state::{Recorded, RecordingState, ReportCommand, ReportSource};

    use super::*;
    use crate::net::Reply;
    use crate::net::stub::StubTransport;

    #[test]
    fn every_switch_on_the_sheet_changes_what_is_sent() {
        let store = Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
            "report-switches",
        )));
        let window = store
            .dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            })
            .expect("window")
            .window
            .expect("id");
        store
            .dispatch(Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some("https://example.com/".into()),
                    ..NewTab::default()
                },
            })
            .expect("tab");
        let hub = ReportHub::new(None, Some(store), None, None);
        hub.command(ReportCommand::Open {
            window,
            source: ReportSource::Menu,
        });
        *hub.local.lock() = Some(crate::report_local::Exported {
            path: "local-events.jsonl.gz".into(),
            bytes: 1,
            lines: 3,
        });
        hub.set(|v| v.local_events = Some(3));
        let rows = attached_rows(&hub.view());
        assert_eq!(rows.len(), 4, "a switch is missing from the sheet");
        assert!(rows.iter().all(|row| !row.disabled));
        for row in rows {
            let before = hub.preview_payload();
            assert_eq!(hub.preview_payload(), before);
            hub.command(ReportCommand::SetAttach {
                key: row.key,
                on: !row.on,
            });
            assert_ne!(
                hub.preview_payload(),
                before,
                "the \"{}\" switch changes nothing that is sent",
                row.title
            );
        }
    }

    #[test]
    fn the_os_version_never_takes_the_window_counts_key() {
        assert_eq!(os_version_key("windows"), "windows_os");
        assert_eq!(os_version_key("macos"), "macos");
        assert_eq!(os_version_key("linux"), "linux");
    }

    struct Failing {
        hub: Arc<ReportHub>,
        store: Arc<state::BrowserStore>,
        window: WindowId,
        stub: Arc<StubTransport>,
        dir: tempfile::TempDir,
    }

    impl Failing {
        fn new(launch: &str) -> Failing {
            Failing::at(launch, "/complete")
        }

        fn at(launch: &str, step: &'static str) -> Failing {
            Failing::answering(
                launch,
                Box::new(move |_, url, _| answer(if url.ends_with(step) { 429 } else { 201 })),
            )
        }

        fn answering(launch: &str, handler: crate::net::stub::Handler) -> Failing {
            let store = Arc::new(crate::test_fixtures::fresh_store(IdGen::with_launch(
                launch,
            )));
            let window = store
                .dispatch(Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: None,
                    url: None,
                    frame: None,
                })
                .expect("window")
                .window
                .expect("id");
            open_tab(&store, &window);
            let stub = StubTransport::new(handler);
            let dir = tempfile::tempdir().expect("dir");
            let hub = ReportHub::new(
                Some(stub.clone()),
                Some(Arc::clone(&store)),
                Some(dir.path().to_path_buf()),
                None,
            );
            hub.command(ReportCommand::Open {
                window: window.clone(),
                source: ReportSource::Menu,
            });
            hub.command(ReportCommand::SetTitle("Black picture".into()));
            hub.command(ReportCommand::SetDescription("Sound only.".into()));
            let path = dir.path().join("recording.mp4");
            std::fs::write(&path, b"abc").expect("recording");
            hub.set(|v| {
                v.recording = RecordingState::Ready(Recorded {
                    path: path.to_string_lossy().into_owned(),
                    thumbnail: None,
                    seconds: 1.0,
                    bytes: 3,
                    include_pages: false,
                    picture_in_picture: false,
                    withheld_windows: 0,
                });
            });
            Failing {
                hub,
                store,
                window,
                stub,
                dir,
            }
        }

        fn relaunch(&mut self) {
            self.hub.settle();
            self.hub = ReportHub::new(
                Some(self.stub.clone()),
                Some(Arc::clone(&self.store)),
                Some(self.dir.path().to_path_buf()),
                None,
            );
            self.hub.command(ReportCommand::Open {
                window: self.window.clone(),
                source: ReportSource::Menu,
            });
        }

        fn update_from_a_version_that_kept_no_record(&mut self) {
            self.hub.settle();
            let saved = self.dir.path().join(crate::report_draft::SAVED_DRAFT_DOC);
            let bytes = std::fs::read(&saved).expect("saved draft");
            let mut doc: Value = serde_json::from_slice(&bytes).expect("json");
            let created = doc["pending"]["created"].as_object_mut().expect("created");
            assert!(created.remove("asked").is_some());
            std::fs::write(&saved, doc.to_string()).expect("saved draft");
            self.relaunch();
        }

        fn send(&self) -> Vec<Value> {
            self.hub.command(ReportCommand::Send);
            self.hub.settle();
            let calls = self.stub.calls.lock();
            calls
                .iter()
                .filter(|call| call.1.ends_with("/feedback"))
                .map(|call| serde_json::from_slice(call.3.as_deref().expect("body")).expect("json"))
                .collect()
        }

        fn previewed(&self) -> Value {
            self.hub.command(ReportCommand::SetPreview(true));
            let text = self.hub.view().payload_preview.clone().expect("preview");
            serde_json::from_str::<Value>(&text).expect("json")["diagnostics"].clone()
        }
    }

    fn answer(status: u16) -> Reply {
        Reply {
            status,
            body: json!({"id": "FB-1", "upload_token": "tok"})
                .to_string()
                .into_bytes(),
            ..Reply::default()
        }
    }

    fn open_tab(store: &state::BrowserStore, window: &WindowId) {
        store
            .dispatch(Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some("https://example.com/".into()),
                    ..NewTab::default()
                },
            })
            .expect("tab");
    }

    #[test]
    fn try_again_after_a_change_on_the_sheet_sends_what_the_sheet_now_says() {
        let failing = Failing::new("report-retry");
        let hub = &failing.hub;
        assert_eq!(failing.send().len(), 1);
        assert_eq!(
            failing.send().len(),
            1,
            "nothing changed, so the report is resumed"
        );
        let changes = attached_rows(&hub.view())
            .into_iter()
            .filter(|row| !row.disabled)
            .map(|row| ReportCommand::SetAttach {
                key: row.key,
                on: !row.on,
            })
            .chain([ReportCommand::SetTitle("Black video".into())]);
        for (sent, change) in changes.enumerate() {
            let what = format!("{change:?}");
            hub.command(change);
            let bodies = failing.send();
            assert_eq!(bodies.len(), sent + 2, "{what} was never sent");
            let preview: Value = serde_json::from_str(&hub.preview_payload()).expect("json");
            assert_eq!(bodies.last(), Some(&preview), "after {what}");
        }
    }

    #[test]
    fn a_report_that_may_be_filed_is_resumed_after_an_update_until_the_sheet_changes() {
        let mut failing = Failing::new("report-saved-earlier");
        assert_eq!(failing.send().len(), 1);
        failing.update_from_a_version_that_kept_no_record();
        assert_eq!(failing.send().len(), 1, "it was posted a second time");
        failing.relaunch();
        assert_eq!(failing.send().len(), 1, "it was posted a second time");
        let preview = failing.previewed();
        assert_eq!(
            preview.get("system"),
            None,
            "Preview shows what was not sent"
        );
        assert_eq!(preview.get("settings"), None);
        for (sent, change) in [
            ReportCommand::SetTitle("Black video".into()),
            ReportCommand::SetDescription("No picture.".into()),
            ReportCommand::SetContact("me@example.com".into()),
            ReportCommand::SetWatch(true),
            ReportCommand::SetAttach {
                key: ui::report::state::AttachmentKey::System,
                on: false,
            },
            ReportCommand::SetAttach {
                key: ui::report::state::AttachmentKey::Settings,
                on: false,
            },
            ReportCommand::SetAttach {
                key: ui::report::state::AttachmentKey::Page,
                on: true,
            },
        ]
        .into_iter()
        .enumerate()
        {
            failing.update_from_a_version_that_kept_no_record();
            let what = format!("{change:?}");
            failing.hub.command(change);
            failing.relaunch();
            assert_eq!(failing.send().len(), sent + 2, "{what} was never sent");
        }
        assert_eq!(failing.send().last().expect("sent")["title"], "Black video");
    }

    #[test]
    fn an_app_update_alone_never_posts_a_failed_report_again() {
        let mut failing = Failing::new("report-after-update");
        assert_eq!(failing.send().len(), 1);
        failing.hub.settle();
        let saved = failing
            .dir
            .path()
            .join(crate::report_draft::SAVED_DRAFT_DOC);
        let current = crate::cli::current_app_version();
        let doc = std::fs::read_to_string(&saved).expect("saved draft");
        assert!(doc.contains(&current));
        std::fs::write(&saved, doc.replace(&current, "0.0.1")).expect("saved draft");
        failing.relaunch();
        assert_eq!(
            failing.previewed()["system"]["app"],
            "Ardia 0.0.1",
            "Preview shows what was posted"
        );
        assert_eq!(failing.send().len(), 1, "it was posted a second time");
    }

    #[test]
    fn a_report_that_cannot_be_filed_yet_is_sent_as_the_sheet_says_after_an_update() {
        let mut failing = Failing::at("report-saved-mid-upload", "/files/recording.mp4");
        assert_eq!(failing.send().len(), 1);
        failing.update_from_a_version_that_kept_no_record();
        let bodies = failing.send();
        assert_eq!(bodies.len(), 2, "the report it posted was resumed");
        assert!(bodies[1]["diagnostics"]["system"].is_object());
    }

    #[test]
    fn a_report_posted_again_carries_the_details_read_for_it() {
        let failing = Failing::new("report-posted-again");
        let posted = failing.send()[0]["diagnostics"].clone();
        open_tab(&failing.store, &failing.window);
        failing.hub.command(ReportCommand::Close);
        failing.hub.command(ReportCommand::Open {
            window: failing.window.clone(),
            source: ReportSource::Menu,
        });
        failing
            .hub
            .command(ReportCommand::SetTitle("Black video".into()));
        let previewed = failing.previewed();
        let bodies = failing.send();
        assert_eq!(bodies[1]["diagnostics"], previewed);
        assert_eq!(
            bodies[1]["diagnostics"]["system"]["tabs"].as_u64(),
            posted["system"]["tabs"].as_u64().map(|tabs| tabs + 1),
            "the first report's details went with the second"
        );
    }

    #[test]
    fn preview_shows_what_is_being_posted_however_the_sheet_changes_meanwhile() {
        let (reached, requests) = mpsc::channel::<String>();
        let (answered, answers) = mpsc::channel::<u16>();
        let answers = Mutex::new(answers);
        let failing = Failing::answering(
            "report-in-flight",
            Box::new(move |_, url, _| {
                reached.send(url.to_owned()).expect("the test is waiting");
                answer(answers.lock().recv().expect("answer"))
            }),
        );
        let preview = || {
            failing.hub.command(ReportCommand::SetPreview(true));
            let text = failing.hub.view().payload_preview.clone().expect("preview");
            serde_json::from_str::<Value>(&text).expect("json")
        };
        let flip_switches = || {
            for row in attached_rows(&failing.hub.view()) {
                failing.hub.command(ReportCommand::SetAttach {
                    key: row.key,
                    on: !row.on,
                });
            }
        };
        let step = |ends_with: &str, status: u16, posted: Option<&Value>| {
            let url = requests
                .recv_timeout(Duration::from_secs(10))
                .expect("request");
            assert!(url.ends_with(ends_with), "{url}");
            let posted = posted.cloned().unwrap_or_else(|| {
                let calls = failing.stub.calls.lock();
                serde_json::from_slice(calls[0].3.as_deref().expect("body")).expect("json")
            });
            open_tab(&failing.store, &failing.window);
            failing.hub.command(ReportCommand::Open {
                window: failing.window.clone(),
                source: ReportSource::Menu,
            });
            flip_switches();
            assert_eq!(
                preview()["diagnostics"],
                posted["diagnostics"],
                "during {ends_with}"
            );
            flip_switches();
            answered.send(status).expect("the send is waiting");
            posted
        };
        failing.hub.command(ReportCommand::Send);
        let posted = step("/feedback", 201, None);
        step("/files/recording.mp4", 201, Some(&posted));
        step("/complete", 429, Some(&posted));
        failing.hub.settle();
        failing.hub.command(ReportCommand::Send);
        step("/complete", 201, Some(&posted));
        failing.hub.settle();
        assert!(failing.hub.view().sent.is_some());
    }

    #[test]
    fn try_again_on_a_report_without_files_resumes_it_until_the_sheet_changes() {
        let failing = Failing::new("report-without-files");
        failing.hub.set(|v| v.recording = RecordingState::default());
        assert_eq!(failing.send().len(), 1);
        assert_eq!(failing.send().len(), 1, "it was posted a second time");
        failing
            .hub
            .command(ReportCommand::SetTitle("Black video".into()));
        assert_eq!(failing.send().len(), 2, "the new title was never sent");
    }

    #[test]
    fn send_posts_the_details_that_were_previewed() {
        let failing = Failing::new("report-preview");
        let previewed = failing.previewed();
        open_tab(&failing.store, &failing.window);
        let bodies = failing.send();
        assert_eq!(bodies[0]["diagnostics"], previewed);
        open_tab(&failing.store, &failing.window);
        failing.hub.command(ReportCommand::Close);
        failing.hub.command(ReportCommand::Open {
            window: failing.window.clone(),
            source: ReportSource::Menu,
        });
        assert_eq!(failing.previewed(), previewed, "after reopening the sheet");
        assert_eq!(failing.send().len(), 1, "a new tab isn't a new report");
    }

    #[test]
    fn opening_the_sheet_reads_the_engine_version_for_the_report() {
        let hub = ReportHub::new(None, None, None, None);
        let open = || {
            hub.command(ReportCommand::Open {
                window: WindowId::new("w"),
                source: ReportSource::Menu,
            });
            serde_json::from_str::<Value>(&hub.preview_payload()).expect("json")
        };
        assert_eq!(open()["diagnostics"]["system"].get("engine"), None);
        hub.details
            .read_engine_with(Arc::new(|| Some("149.0.7827.0".into())));
        assert_eq!(
            open()["diagnostics"]["system"]["engine"],
            "Chromium 149.0.7827.0"
        );
    }
}
