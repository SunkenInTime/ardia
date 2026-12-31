use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mobile_store::outbox::{MOST_ITEMS, outbox_dir};
use mobile_store::{DATABASE_FILE, now_ms};
use mobile_sync::companion::SendState;
use mobile_sync::{LocalFile, SyncKeys};

use super::*;
use crate::tests::{MAC, config, mac_folder, mac_log, path_text, phone_browsing, sync_entropy};

const DAY_MS: i64 = 86_400_000;

pub(crate) struct Rig {
    dir: tempfile::TempDir,
    device: String,
    entropy: Vec<u8>,
    pub(crate) core: Arc<Core>,
    folder: Arc<dyn SyncFolder>,
    store: Arc<FlakyStore>,
}

impl Rig {
    pub(crate) async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Shared", "Local", "Group"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        let entropy = sync_entropy(11);
        mac_folder(&dir.path().join("Shared"), &entropy);
        let folder = sync_folder_at(path_text(&dir.path().join("Shared"))).unwrap();
        let store = Arc::new(FlakyStore {
            inner: sync_store_at(path_text(&dir.path().join("Local"))).unwrap(),
            failing: AtomicBool::new(false),
        });
        let device = sync_new_device_id().unwrap();
        sync_prepare_fresh(store.clone(), device.clone(), Vec::new()).unwrap();
        let group = dir.path().join("Group");
        let core = Core::open(config(dir.path(), Some(&group))).await.unwrap();
        Self {
            dir,
            device,
            entropy,
            core,
            folder,
            store,
        }
    }

    fn group(&self) -> PathBuf {
        self.dir.path().join("Group")
    }

    async fn start(&self) -> Arc<SyncSession> {
        self.core
            .start_sync(
                SyncStart {
                    device_id: self.device.clone(),
                    secret: self.entropy.clone(),
                    folder_identity: "file:///shared/".to_owned(),
                    chain_seen: false,
                    takes_mac_engine: false,
                },
                Arc::clone(&self.folder),
                self.store.clone(),
            )
            .await
            .unwrap()
            .session
    }

    pub(crate) async fn paired(&self) -> (Arc<SyncSession>, String) {
        let session = self.start().await;
        let cycle = session.cycle(phone_browsing(), false, None).await.unwrap();
        let profile = cycle.snapshot.unwrap().view.profiles[0].sync_id.clone();
        (session, profile)
    }

    fn enqueue(&self, action: OutboxAction) -> String {
        self.enqueue_at(action, now_ms())
    }

    fn enqueue_at(&self, action: OutboxAction, at: i64) -> String {
        outbox_enqueue(path_text(&self.group()), action, at).unwrap()
    }

    fn hand_over_legacy(&self, url: &str, wire_key: &str, created_ms: i64, route: &str) -> String {
        let id = format!("{created_ms:013}-{wire_key}");
        let dir = outbox_dir(&self.group());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(format!("{id}.json")),
            serde_json::to_vec(&serde_json::json!({
                "v": 1, "id": id, "createdMs": created_ms, "sendKey": wire_key, "kind": "sendToMac",
                "url": url, "title": "Shared page", "deviceId": MAC, "spaceId": route,
            }))
            .unwrap(),
        )
        .unwrap();
        id
    }

    fn item_path(&self, id: &str) -> PathBuf {
        outbox_dir(&self.group()).join(format!("{id}.json"))
    }

    fn queued(&self) -> usize {
        std::fs::read_dir(outbox_dir(&self.group())).map_or(0, |entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .count()
        })
    }

    pub(crate) fn published(&self, profile: &str) -> Vec<serde_json::Value> {
        published_ops(&self.dir.path().join("Shared"), &self.entropy, profile)
    }
}

fn published_ops(shared: &Path, entropy: &[u8], profile: &str) -> Vec<serde_json::Value> {
    let keys = SyncKeys::from_entropy(entropy).unwrap();
    let tag = keys.scope_tag(&format!("p:{profile}"));
    let Ok(entries) = std::fs::read_dir(shared.join(keys.chain_tag()).join(&tag)) else {
        return Vec::new();
    };
    let mut ops = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().into_string().unwrap();
        let Some(id) = name.strip_suffix(".nns") else {
            continue;
        };
        let sealed = std::fs::read(entry.path()).unwrap();
        let Ok(opened) = keys.open(&sealed, &tag, id) else {
            continue;
        };
        let payload: serde_json::Value = serde_json::from_slice(&opened).unwrap();
        if let Some(list) = payload["ops"].as_array() {
            ops.extend(list.iter().cloned());
        }
    }
    ops
}

fn op_keys(ops: &[serde_json::Value], url: &str) -> Vec<String> {
    ops.iter()
        .filter(|op| op["v"]["u"].as_str() == Some(url))
        .filter_map(|op| op["k"].as_str().map(str::to_owned))
        .collect()
}

pub(crate) fn count_ops(ops: &[serde_json::Value], prefix: &str, url: &str) -> usize {
    ops.iter()
        .filter(|op| op["k"].as_str().is_some_and(|k| k.starts_with(prefix)))
        .filter(|op| op["v"]["u"].as_str() == Some(url))
        .count()
}

fn send_to_mac(url: &str) -> OutboxAction {
    OutboxAction::SendToMac {
        url: url.to_owned(),
        title: "Shared page".to_owned(),
        device_id: MAC.to_owned(),
        space_id: None,
    }
}

fn save_bookmark(url: &str) -> OutboxAction {
    OutboxAction::SaveBookmark {
        url: url.to_owned(),
        title: "Saved page".to_owned(),
        space_id: None,
    }
}

async fn outbox_events(events: &EventStream) -> Vec<CoreEvent> {
    let mut seen = Vec::new();
    while let Ok(Some(event)) =
        tokio::time::timeout(Duration::from_millis(150), events.next()).await
    {
        if matches!(
            event,
            CoreEvent::OutboxIngested { .. }
                | CoreEvent::OutboxWaiting { .. }
                | CoreEvent::OutboxDropped { .. }
        ) {
            seen.push(event);
        }
    }
    seen
}

struct FlakyStore {
    inner: Arc<dyn LocalStore>,
    failing: AtomicBool,
}

impl LocalStore for FlakyStore {
    fn read(&self, file: LocalFile) -> Result<Option<Vec<u8>>, LocalStoreError> {
        self.inner.read(file)
    }

    fn write(&self, file: LocalFile, bytes: Vec<u8>) -> Result<(), LocalStoreError> {
        if self.failing.load(Ordering::SeqCst) {
            return Err(LocalStoreError::Unavailable);
        }
        self.inner.write(file, bytes)
    }

    fn remove(&self, file: LocalFile) -> Result<(), LocalStoreError> {
        self.inner.remove(file)
    }

    fn set_aside(&self, file: LocalFile, reason: String) -> Result<(), LocalStoreError> {
        self.inner.set_aside(file, reason)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sends_wait_without_a_session_and_go_out_once_a_session_starts() {
    let rig = Rig::new().await;
    let events = rig.core.events();
    rig.enqueue(send_to_mac("https://send.example/"));
    rig.enqueue(save_bookmark("https://keep.example/"));
    rig.enqueue(OutboxAction::Open {
        url: "https://open.example/".to_owned(),
    });

    let report = rig.core.ingest_outbox().await.unwrap();
    assert_eq!(
        (report.applied, report.waiting, report.delivered),
        (1, 2, 0)
    );
    assert_eq!(rig.queued(), 2);
    assert_eq!(
        outbox_events(&events).await,
        vec![
            CoreEvent::OutboxIngested { count: 1 },
            CoreEvent::OutboxWaiting { count: 2 }
        ]
    );

    let session = rig.start().await;
    let before_view = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((before_view.waiting, before_view.delivered), (2, 0));
    assert_eq!(rig.queued(), 2);

    let first = session.cycle(phone_browsing(), false, None).await.unwrap();
    let profile = first.snapshot.unwrap().view.profiles[0].sync_id.clone();
    assert_eq!(rig.queued(), 1);
    assert_eq!(
        count_ops(&rig.published(&profile), "send:", "https://send.example/"),
        0
    );
    assert_eq!(
        outbox_events(&events).await,
        vec![CoreEvent::OutboxWaiting { count: 1 }]
    );
    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(rig.queued(), 0);
    assert_eq!(
        outbox_events(&events).await,
        vec![CoreEvent::OutboxWaiting { count: 0 }]
    );
    let ops = rig.published(&profile);
    assert_eq!(count_ops(&ops, "send:", "https://send.example/"), 1);
    assert_eq!(count_ops(&ops, "bm:", "https://keep.example/"), 1);
    session.retire().await.unwrap();
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shared_page_stays_in_the_outbox_until_its_tab_is_saved() {
    let rig = Rig::new().await;
    let url = "https://unsaved.example/";
    rig.enqueue(OutboxAction::Open {
        url: url.to_owned(),
    });
    let disk = rusqlite::Connection::open(rig.dir.path().join("Core").join(DATABASE_FILE)).unwrap();
    let left_after_a_kill = || {
        let rows = |table: &str| -> i64 {
            disk.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
        };
        (rows("tabs"), rows("outbox_applied"), rig.queued())
    };
    disk.execute_batch(
        "CREATE TRIGGER refuse_tabs BEFORE INSERT ON tabs
         BEGIN SELECT abs(-9223372036854775807 - 1); END;",
    )
    .unwrap();

    let refused = rig.core.ingest_outbox().await;
    assert_eq!(left_after_a_kill(), (0, 0, 1));
    assert_eq!(
        refused,
        Err(CoreError::Storage {
            code: StorageCode::Io
        })
    );

    disk.execute_batch("DROP TRIGGER refuse_tabs;").unwrap();
    assert_eq!(rig.core.ingest_outbox().await.unwrap().applied, 1);
    assert_eq!(left_after_a_kill(), (1, 1, 0));
    let open = rig.core.tabs().snapshot().open;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].url, url);
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_crash_after_the_handoff_never_sends_twice() {
    let rig = Rig::new().await;
    let (session, profile) = rig.paired().await;

    let recorded = rig.enqueue(send_to_mac("https://recorded.example/"));
    let kept = std::fs::read(rig.item_path(&recorded)).unwrap();
    let handed = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((handed.delivered, handed.waiting), (0, 1));
    let replay = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((replay.delivered, replay.waiting), (0, 1));
    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(rig.queued(), 0);
    std::fs::write(rig.item_path(&recorded), &kept).unwrap();
    let after = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((after.delivered, after.waiting), (0, 0));
    assert_eq!(rig.queued(), 0);

    let unrecorded = rig.enqueue(send_to_mac("https://unrecorded.example/"));
    session
        .send(
            "https://unrecorded.example/".to_owned(),
            "Shared page".to_owned(),
            MAC.to_owned(),
            profile.clone(),
            unrecorded,
        )
        .await
        .unwrap();
    let joined = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((joined.delivered, joined.waiting), (0, 1));

    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(rig.queued(), 0);
    let ops = rig.published(&profile);
    assert_eq!(count_ops(&ops, "send:", "https://recorded.example/"), 1);
    assert_eq!(count_ops(&ops, "send:", "https://unrecorded.example/"), 1);
    session.retire().await.unwrap();
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn duplicate_items_and_racing_drains_deliver_once() {
    let rig = Rig::new().await;
    let (session, profile) = rig.paired().await;
    rig.enqueue(save_bookmark("https://twice.example/"));
    rig.enqueue(save_bookmark("https://twice.example/"));
    for n in 0..6 {
        rig.enqueue(send_to_mac(&format!("https://race.example/{n}")));
    }

    let (a, b) = tokio::join!(rig.core.ingest_outbox(), rig.core.ingest_outbox());
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.delivered + b.delivered, 2);
    assert_eq!(rig.queued(), 6);

    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(rig.queued(), 0);
    let ops = rig.published(&profile);
    assert_eq!(count_ops(&ops, "bm:", "https://twice.example/"), 1);
    for n in 0..6 {
        assert_eq!(
            count_ops(&ops, "send:", &format!("https://race.example/{n}")),
            1
        );
    }
    session.retire().await.unwrap();
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sends_stay_queued_while_sync_cannot_save_and_go_out_after() {
    let rig = Rig::new().await;
    let (session, profile) = rig.paired().await;
    let events = rig.core.events();
    rig.store.failing.store(true, Ordering::SeqCst);
    rig.enqueue(send_to_mac("https://offline.example/"));
    rig.enqueue(send_to_mac("https://offline.example/2"));

    let report = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((report.delivered, report.waiting), (0, 2));
    assert_eq!(rig.queued(), 2);
    assert_eq!(
        outbox_events(&events).await,
        vec![CoreEvent::OutboxWaiting { count: 2 }]
    );

    rig.store.failing.store(false, Ordering::SeqCst);
    let report = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((report.delivered, report.waiting), (0, 2));
    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(rig.queued(), 0);
    let ops = rig.published(&profile);
    assert_eq!(count_ops(&ops, "send:", "https://offline.example/"), 1);
    assert_eq!(count_ops(&ops, "send:", "https://offline.example/2"), 1);
    session.retire().await.unwrap();
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_send_stays_in_the_outbox_until_a_cycle_publishes_it() {
    let rig = Rig::new().await;
    let (session, profile) = rig.paired().await;
    let id = rig.enqueue(send_to_mac("https://pending.example/"));

    let handed = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((handed.delivered, handed.waiting), (0, 1));
    assert_eq!(
        session.send_state(id.clone(), None).await.unwrap(),
        SendState::Queued
    );

    rig.store.failing.store(true, Ordering::SeqCst);
    let failed = session.cycle(phone_browsing(), false, None).await;
    rig.store.failing.store(false, Ordering::SeqCst);
    assert!(failed.is_err());
    assert_eq!(rig.queued(), 1);
    assert_eq!(
        count_ops(
            &rig.published(&profile),
            "send:",
            "https://pending.example/"
        ),
        0
    );
    let waiting = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((waiting.delivered, waiting.waiting), (0, 1));

    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(rig.queued(), 0);
    assert_eq!(
        session
            .send_state(id.clone(), Some(profile.clone()))
            .await
            .unwrap(),
        SendState::Published
    );
    assert_eq!(
        count_ops(
            &rig.published(&profile),
            "send:",
            "https://pending.example/"
        ),
        1
    );
    std::fs::write(
        rig.item_path(&id),
        serde_json::to_vec(&serde_json::json!({
            "v": 1, "id": id, "createdMs": now_ms(), "kind": "sendToMac",
            "url": "https://pending.example/", "title": "Shared page", "deviceId": MAC, "spaceId": null,
        }))
        .unwrap(),
    )
    .unwrap();
    let replayed = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((replayed.delivered, replayed.waiting), (0, 0));
    assert_eq!(rig.queued(), 0);
    session.retire().await.unwrap();
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_oversized_and_undeliverable_items_are_dropped_with_a_count() {
    let rig = Rig::new().await;
    let (session, profile) = rig.paired().await;
    let events = rig.core.events();
    rig.enqueue(OutboxAction::SendToMac {
        url: "https://nobody.example/".to_owned(),
        title: String::new(),
        device_id: "goneaaaaaaaaaaaaaaaaaaaaaa".to_owned(),
        space_id: None,
    });
    rig.enqueue(OutboxAction::SendToMac {
        url: "https://self.example/".to_owned(),
        title: String::new(),
        device_id: rig.device.clone(),
        space_id: None,
    });
    let long_url = format!("https://long.example/{}", "a".repeat(9 * 1024));
    rig.enqueue(send_to_mac(&long_url));
    rig.enqueue(OutboxAction::SaveBookmark {
        url: "https://elsewhere.example/".to_owned(),
        title: "Saved".to_owned(),
        space_id: Some("unknownspaceaaaaaaaaaaaaaa".to_owned()),
    });
    let dir = outbox_dir(&rig.group());
    std::fs::write(dir.join("not-an-item.json"), b"{").unwrap();
    let now = now_ms();
    let forged = format!("{now:013}-0b6f6f4e-8a3b-4e0e-9c55-6f1f7c1f0b2a");
    std::fs::write(
        dir.join(format!("{forged}.json")),
        format!(
            r#"{{"v":1,"id":"{forged}","createdMs":{now},"kind":"sendToMac","url":"https://x.example/","title":"","deviceId":"mac\u0007","spaceId":null}}"#
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join(format!(
            "{now:013}-0b6f6f4e-8a3b-4e0e-9c55-6f1f7c1f0b2b.json"
        )),
        vec![b' '; 70 * 1024],
    )
    .unwrap();

    let report = rig.core.ingest_outbox().await.unwrap();
    assert_eq!(
        (
            report.delivered,
            report.refused,
            report.set_aside,
            report.waiting
        ),
        (1, 3, 3, 0)
    );
    assert_eq!(rig.queued(), 0);
    assert_eq!(
        outbox_events(&events).await,
        vec![CoreEvent::OutboxDropped {
            refused: 3,
            expired: 0
        }]
    );
    session.cycle(phone_browsing(), false, None).await.unwrap();
    let ops = rig.published(&profile);
    assert_eq!(count_ops(&ops, "bm:", "https://elsewhere.example/"), 1);
    assert_eq!(count_ops(&ops, "send:", &long_url), 0);
    session.retire().await.unwrap();
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_queue_is_capped_by_count_size_and_age() {
    let rig = Rig::new().await;
    let events = rig.core.events();
    let now = now_ms();
    rig.enqueue_at(send_to_mac("https://stale.example/"), now - 8 * DAY_MS);
    for n in 1..MOST_ITEMS {
        rig.enqueue(send_to_mac(&format!("https://queued.example/{n}")));
    }
    assert_eq!(
        outbox_enqueue(
            path_text(&rig.group()),
            send_to_mac("https://one-too-many.example/"),
            now
        ),
        Err(CoreError::OutboxFull {
            limit: MOST_ITEMS as u64
        })
    );

    let report = rig.core.ingest_outbox().await.unwrap();
    assert_eq!(report.expired, 1);
    assert_eq!(report.waiting, u32::try_from(MOST_ITEMS - 1).unwrap());
    assert_eq!(
        outbox_events(&events).await,
        vec![
            CoreEvent::OutboxDropped {
                refused: 0,
                expired: 1
            },
            CoreEvent::OutboxWaiting {
                count: u32::try_from(MOST_ITEMS - 1).unwrap()
            }
        ]
    );
    rig.enqueue(send_to_mac("https://room-again.example/"));
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_share_the_expo_app_already_sent_joins_its_wire_key_and_goes_out_once() {
    let rig = Rig::new().await;
    let (session, profile) = rig.paired().await;
    let wire = "6a1d0c4e-2f7b-4c1e-9a55-0d7f3b1c2e9a";
    let url = "https://expo-sent.example/";
    let created = now_ms() - 60_000;
    session
        .send(
            url.to_owned(),
            "Shared page".to_owned(),
            MAC.to_owned(),
            profile.clone(),
            wire.to_owned(),
        )
        .await
        .unwrap();
    let id = rig.hand_over_legacy(url, wire, created, &profile);
    let kept = std::fs::read(rig.item_path(&id)).unwrap();

    let handed = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((handed.delivered, handed.waiting), (0, 1));
    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(rig.queued(), 0);
    assert_eq!(
        op_keys(&rig.published(&profile), url),
        vec![format!("send:{wire}")]
    );

    std::fs::write(rig.item_path(&id), &kept).unwrap();
    let replayed = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((replayed.delivered, replayed.waiting), (0, 0));
    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(
        op_keys(&rig.published(&profile), url),
        vec![format!("send:{wire}")]
    );
    session.retire().await.unwrap();
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_share_routed_but_never_sent_goes_out_under_its_wire_key() {
    let rig = Rig::new().await;
    let (session, profile) = rig.paired().await;
    let wire = "9e3b7a10-5c2d-4f8e-b1a4-7c6d5e4f3a2b";
    let url = "https://expo-routed.example/";
    rig.hand_over_legacy(url, wire, now_ms() - 60_000, &profile);

    let handed = rig.core.ingest_outbox().await.unwrap();
    assert_eq!((handed.delivered, handed.waiting), (0, 1));
    assert_eq!(
        session
            .send_state(wire.to_owned(), Some(profile.clone()))
            .await
            .unwrap(),
        SendState::Queued
    );
    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(rig.queued(), 0);
    assert_eq!(
        op_keys(&rig.published(&profile), url),
        vec![format!("send:{wire}")]
    );
    assert_eq!(
        session
            .send_state(wire.to_owned(), Some(profile.clone()))
            .await
            .unwrap(),
        SendState::Published
    );
    session.retire().await.unwrap();
    rig.core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_space_deleted_on_the_mac_leaves_the_phone_in_the_same_sync() {
    let rig = Rig::new().await;
    let work = "workaaaaaaaaaaaaaaaaaaaaaa";
    let shared = rig.dir.path().join("Shared");
    let say = |scope: &str, seq: u32, id: &str, ops: String| {
        mac_log(&shared, &rig.entropy, scope, seq, id, &ops);
    };
    say(
        "app",
        2,
        "maaaaaaaaaaaaaaaaaaaaaaaad",
        format!(
            r#"[{{"k":"prof:{work}","h":"0muorpc10.0000.{MAC}","v":{{"n":"Work"}}}},{{"k":"dev:{MAC}","h":"0muorpc10.0001.{MAC}","v":{{"n":"MacBook","k":"mac","c":"one"}}}}]"#
        ),
    );
    say(
        "spaces",
        1,
        "maaaaaaaaaaaaaaaaaaaaaaaaf",
        format!(
            r#"[{{"k":"spaces:one","h":"0muorpc10.0002.{MAC}","v":{{"h":["personalaaaaaaaaaaaaaaaa","{work}"],"g":{{}},"o":[]}}}}]"#
        ),
    );
    let (tabs, history) = (rig.core.tabs(), rig.core.history());
    let request = mobile_store::OpenRequest {
        space_id: Some(work.to_owned()),
        ..mobile_store::OpenRequest::new("https://work.example/", mobile_store::TabOrigin::Typed)
    };
    let open = mobile_store::TabAction::Open { request };
    let tab = tabs.apply(open, 1).unwrap().opened.unwrap().id;
    let visit = mobile_store::history::VisitInput {
        url: "https://work.example/".to_owned(),
        title: "Work".to_owned(),
        transition: mobile_store::history::Transition::Link,
        space_id: Some(work.to_owned()),
        visited_ms: now_ms(),
        is_private: false,
    };
    history.record_visit(visit).await.unwrap();
    let local = || {
        let mut local = phone_browsing();
        local.visits = Some(vec![mobile_sync::LocalVisitRecord {
            url: "https://work.example/".to_owned(),
            title: "Work".to_owned(),
            visited_at_ms: vec![1_790_812_700_000],
            profile_sync_id: Some(work.to_owned()),
        }]);
        local
    };
    let session = rig.start().await;
    session.cycle(local(), false, None).await.unwrap();
    assert_eq!(tabs.spaces().len(), 2);
    assert!(tabs.snapshot().open.iter().any(|open| open.id == tab));

    say(
        "spaces",
        2,
        "maaaaaaaaaaaaaaaaaaaaaaaae",
        format!(
            r#"[{{"k":"spaces:one","h":"0muorpc20.0000.{MAC}","v":{{"h":["personalaaaaaaaaaaaaaaaa"],"g":{{"{work}":20}},"o":[]}}}}]"#
        ),
    );
    let events = rig.core.events();
    session.cycle(local(), false, None).await.unwrap();
    assert_eq!(tabs.spaces().len(), 1);
    assert_eq!(tabs.snapshot().open, []);
    assert_eq!(tabs.snapshot().archived_count, 1);
    let left = history.days(None, String::new(), 10, 0).await.unwrap();
    assert_eq!(left.days, []);
    assert!(!format!("{:?}", rig.published("personalaaaaaaaaaaaaaaaa")).contains("work.example"));
    let mut unlisted = false;
    while !unlisted {
        let next = tokio::time::timeout(Duration::from_secs(5), events.next()).await;
        unlisted = next.expect("its icons are dropped") == Some(CoreEvent::IconsUnlisted);
    }

    assert!(tabs.fetch_archived(tab.clone()).await.unwrap());
    let restore = mobile_store::TabAction::RestoreArchived {
        id: tab.clone(),
        selecting: true,
    };
    tabs.apply(restore, 2).unwrap();
    session.cycle(local(), false, None).await.unwrap();
    assert_eq!(tabs.snapshot().open[0].id, tab);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_has_no_space_stays_when_the_default_space_is_deleted() {
    let rig = Rig::new().await;
    let (work, home) = ("workaaaaaaaaaaaaaaaaaaaaaa", "personalaaaaaaaaaaaaaaaa");
    let shared = rig.dir.path().join("Shared");
    let say = |scope: &str, seq: u32, id: &str, ops: String| {
        mac_log(&shared, &rig.entropy, scope, seq, id, &ops);
    };
    say(
        "app",
        2,
        "maaaaaaaaaaaaaaaaaaaaaaaad",
        format!(
            r#"[{{"k":"prof:{work}","h":"0muorpc10.0000.{MAC}","v":{{"n":"Work","d":true}}}},{{"k":"prof:{home}","h":"0muorpc10.0001.{MAC}","v":{{"n":"Personal"}}}},{{"k":"dev:{MAC}","h":"0muorpc10.0002.{MAC}","v":{{"n":"MacBook","k":"mac","c":"one"}}}}]"#
        ),
    );
    say(
        "spaces",
        1,
        "maaaaaaaaaaaaaaaaaaaaaaaaf",
        format!(
            r#"[{{"k":"spaces:one","h":"0muorpc10.0003.{MAC}","v":{{"h":["{home}","{work}"],"g":{{}},"o":[]}}}}]"#
        ),
    );
    let (tabs, history) = (rig.core.tabs(), rig.core.history());
    let url = "https://phone.example/";
    let request = mobile_store::OpenRequest::new(url, mobile_store::TabOrigin::Typed);
    let open = mobile_store::TabAction::Open { request };
    let tab = tabs.apply(open, 1).unwrap().opened.unwrap().id;
    let visit = mobile_store::history::VisitInput {
        url: url.to_owned(),
        title: "Phone".to_owned(),
        transition: mobile_store::history::Transition::Link,
        space_id: None,
        visited_ms: 1,
        is_private: false,
    };
    history.record_visit(visit).await.unwrap();
    let session = rig.start().await;
    session.cycle(phone_browsing(), false, None).await.unwrap();
    let default = |id: &str| tabs.spaces().iter().any(|s| s.id == id && s.is_default);
    assert!(default(work));

    say(
        "spaces",
        2,
        "maaaaaaaaaaaaaaaaaaaaaaaae",
        format!(
            r#"[{{"k":"spaces:one","h":"0muorpc20.0000.{MAC}","v":{{"h":["{home}"],"g":{{"{work}":20}},"o":[]}}}}]"#
        ),
    );
    session.cycle(phone_browsing(), false, None).await.unwrap();
    assert_eq!(tabs.spaces().len(), 1);
    assert_eq!(tabs.spaces()[0].id, home);
    assert_eq!(tabs.snapshot().open[0].id, tab);
    assert_eq!(tabs.snapshot().archived_count, 0);
    let left = history.page(None, String::new(), 10, None).await.unwrap();
    assert_eq!(left.len(), 1);
    assert!(format!("{:?}", rig.published(home)).contains(url));
}

struct Mac<'a>(&'a Path, &'a [u8]);

impl Mac<'_> {
    fn says(&self, seq: u32, computer: &str, has: &[&str], deleted: serde_json::Value) {
        let ops = serde_json::json!([{
            "k": format!("spaces:{computer}"),
            "h": format!("0muorpc{}.0000.{MAC}", 10 + seq),
            "v": { "h": has, "g": deleted, "o": [] },
        }]);
        let id = format!(
            "m{}{}",
            "a".repeat(24),
            ["f", "g", "h", "i"][seq as usize - 1]
        );
        mac_log(self.0, self.1, "spaces", seq, &id, &ops.to_string());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deletion_stays_done_after_sync_starts_over() {
    let (work, home) = ("workaaaaaaaaaaaaaaaaaaaaaa", "personalaaaaaaaaaaaaaaaa");
    for moves_folder in [true, false] {
        let mut rig = Rig::new().await;
        let (shared, entropy) = (rig.dir.path().join("Shared"), rig.entropy.clone());
        let mac = Mac(&shared, &entropy);
        let ops = format!(
            r#"[{{"k":"prof:{work}","h":"0muorpc10.0000.{MAC}","v":{{"n":"Work"}}}},{{"k":"dev:{MAC}","h":"0muorpc10.0001.{MAC}","v":{{"n":"MacBook","k":"mac","c":"one"}}}}]"#
        );
        mac_log(
            &shared,
            &entropy,
            "app",
            2,
            "maaaaaaaaaaaaaaaaaaaaaaaad",
            &ops,
        );
        mac.says(1, "one", &[home], serde_json::json!({ work: 10 }));
        let history = rig.core.history();
        let mut visits = 0;
        let mut visit = async || {
            visits += 1;
            let visit = mobile_store::history::VisitInput {
                url: format!("https://work.example/{visits}"),
                title: "Work".to_owned(),
                transition: mobile_store::history::Transition::Link,
                space_id: Some(work.to_owned()),
                visited_ms: visits,
                is_private: false,
            };
            history.record_visit(visit).await.unwrap();
        };
        let kept = async || {
            history
                .page(None, String::new(), 10, None)
                .await
                .unwrap()
                .len()
        };
        visit().await;
        let mut session = rig.start().await;
        session.cycle(phone_browsing(), false, None).await.unwrap();
        assert_eq!(kept().await, 0);

        visit().await;
        mac.says(2, "two", &[home], serde_json::json!({ work: 10 }));
        if moves_folder {
            let folder = sync_folder_at(path_text(&shared)).unwrap();
            let moved = session.change_folder(folder, "file:///moved/".to_owned());
            moved.await.unwrap();
        } else {
            session.retire().await.unwrap();
            rig.device = sync_new_device_id().unwrap();
            sync_prepare_fresh(rig.store.clone(), rig.device.clone(), Vec::new()).unwrap();
            session = rig.start().await;
        }
        for _ in 0..2 {
            session.cycle(phone_browsing(), false, None).await.unwrap();
            assert_eq!(kept().await, 1, "moves folder: {moves_folder}");
        }
        assert_eq!(rig.core.tabs().spaces().len(), 1);

        mac.says(3, "three", &[home, work], serde_json::json!({}));
        session.cycle(phone_browsing(), false, None).await.unwrap();
        assert_eq!(rig.core.tabs().spaces().len(), 2);
        mac.says(4, "three", &[home], serde_json::json!({ work: 40 }));
        session.cycle(phone_browsing(), false, None).await.unwrap();
        assert_eq!(kept().await, 0);
        assert_eq!(rig.core.tabs().spaces().len(), 1);
        session.retire().await.unwrap();
    }
}
