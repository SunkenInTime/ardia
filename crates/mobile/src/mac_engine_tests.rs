use std::path::Path;
use std::sync::Arc;

use mobile_store::{SettingKey, SettingValue};
use mobile_sync::companion::view::{CustomEngine, ViewSearch};

use super::*;
use crate::tests::{MAC, config, mac_folder, path_text, phone_browsing, sync_entropy};

fn text(value: &str) -> SettingValue {
    SettingValue::Text(value.to_owned())
}

fn mac(engine_id: &str, custom_url: &str) -> ViewSearch {
    ViewSearch {
        engine_id: engine_id.to_owned(),
        custom_url: Some(custom_url.to_owned()),
        custom_engines: vec![CustomEngine {
            id: "c1".to_owned(),
            name: "Docs".to_owned(),
            keyword: "docs".to_owned(),
            url: "https://docs.example/?q=%s".to_owned(),
        }],
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_order_of_mac_changes_and_picks_copies_once_and_keeps_the_pick() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(config(dir.path(), None)).await.unwrap();
    let inner = &core.inner;
    let old = "https://old.example/?q=%s";
    let events = [
        (Some(mac("duckduckgo", old)), Some("duckduckgo.com")),
        (Some(mac("c1", old)), Some("docs.example")),
        (Some(mac("custom", old)), Some("old.example")),
        (Some(mac("custom", "javascript:%s")), None),
        (Some(mac("unknown", old)), None),
        (None, Some("search.brave.com")),
    ];
    for start in 0..4 {
        let (synced_before, chosen) = (start % 2 == 0, start >= 2);
        for order in 0..events.len().pow(4) {
            let fresh = |settings: &mobile_store::settings::Settings| {
                let keys = settings.all().into_iter().map(|(key, ..)| key);
                Ok((keys.map(|key| (key, SettingValue::Unset)).collect(), ()))
            };
            inner.store.update_settings(fresh).unwrap();
            if chosen {
                let kagi = text("kagi");
                let key = SettingKey::SearchEngine;
                inner.store.set_setting(key, &kagi).unwrap();
            }
            if !synced_before {
                inner.store.keep_chosen_search_engine().unwrap();
            }
            inner.reload_engines();
            let mut expected = if chosen { "kagi.com" } else { "google.com" };
            let mut settled = chosen && !synced_before;
            for turn in 0..4 {
                let (search, host) = &events[order / events.len().pow(turn) % events.len()];
                if search.is_some() {
                    inner.take_mac_engine(search.as_ref()).unwrap();
                } else {
                    let key = SettingKey::SearchEngine;
                    core.settings().set(key, text("brave")).unwrap();
                    inner.reload_engines();
                }
                if let Some(host) = host
                    && (search.is_none() || !settled)
                {
                    expected = host;
                    settled = true;
                }
                let used = core.omnibox().current_engine().host;
                assert_eq!(used, expected, "start {start}, order {order}, turn {turn}");
            }
        }
    }
    core.close().await.unwrap();
}

fn publish(shared: &Path, entropy: &[u8], seq: u8, engine: &str) {
    use mobile_sync::SyncFolder as _;
    let keys = mobile_sync::SyncKeys::from_entropy(entropy).unwrap();
    let scope = keys.scope_tag("app");
    let id = format!("maaaaaaaaaaaaaaaaaaaaaaaa{}", char::from(b'c' + seq));
    let hlc = |n: u8| format!("0muorpc00.00{seq}{n}.{MAC}");
    let payload = format!(
        r#"{{"v":1,"kind":"log","device":"{MAC}","seq":{seq},"at":1790812800000,"ops":[{{"k":"set:searchEngine","h":"{}","v":{{"v":"{engine}"}}}},{{"k":"set:customSearchEngines","h":"{}","v":{{"v":[{{"id":"c1","name":"Docs","keyword":"td","url":"https://docs.example/?q=%s"}}]}}}}]}}"#,
        hlc(0),
        hlc(1)
    );
    let sealed = keys.seal(payload.as_bytes(), &scope, &id).unwrap();
    mobile_sync::FsFolder::new(shared)
        .write(&format!("{}/{scope}/{id}.nns", keys.chain_tag()), &sealed)
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_synced_phone_keeps_the_macs_engine_after_relaunch_and_then_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("Shared");
    let local = dir.path().join("Local");
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::create_dir_all(&local).unwrap();
    let entropy = sync_entropy(9);
    mac_folder(&shared, &entropy);
    publish(&shared, &entropy, 2, "c1");
    let folder = sync_folder_at(path_text(&shared)).unwrap();
    let store = sync_store_at(path_text(&local)).unwrap();
    let device = sync_new_device_id().unwrap();
    sync_prepare_fresh(Arc::clone(&store), device.clone(), Vec::new()).unwrap();
    let start = |takes_mac_engine| SyncStart {
        device_id: device.clone(),
        secret: entropy.clone(),
        folder_identity: "file:///shared/".to_owned(),
        chain_seen: true,
        takes_mac_engine,
    };
    let site = "https://team.example/?q=%s".to_owned();
    for (round, host) in ["google.com", "docs.example", "docs.example", "kagi.com"]
        .into_iter()
        .enumerate()
    {
        let core = Core::open(config(dir.path(), None)).await.unwrap();
        let omnibox = core.omnibox();
        if round == 0 {
            let kind = SavedSearchKind::Site;
            omnibox
                .save_site_search(
                    kind,
                    None,
                    "Team".into(),
                    "td".into(),
                    site.clone(),
                    String::new(),
                )
                .unwrap();
        }
        let session = core
            .start_sync(start(round > 0), Arc::clone(&folder), Arc::clone(&store))
            .await
            .unwrap()
            .session;
        let cycle = session.cycle(phone_browsing(), false, None).await.unwrap();
        assert_eq!(cycle.changed > 0, round % 2 == 0, "round {round}");
        assert_eq!(omnibox.current_engine().host, host, "round {round}");
        let scope = omnibox.keyword_search_scope("td".into()).unwrap();
        assert_eq!(scope.host, "team.example");
        match round {
            1 => {
                assert_eq!(omnibox.current_engine().keyword, "td2");
                publish(&shared, &entropy, 3, "duckduckgo");
            }
            2 => core
                .settings()
                .set(SettingKey::SearchEngine, text("kagi"))
                .unwrap(),
            _ => {}
        }
        session.retire().await.unwrap();
        core.close().await.unwrap();
    }
}
