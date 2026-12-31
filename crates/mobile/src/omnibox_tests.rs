use super::*;
use crate::Core;
use crate::tests::config;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_eviction_rebuild_never_exposes_a_partial_patch() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(config(dir.path(), None)).await.unwrap();
    let inner = &core.inner;
    {
        let _build = inner.omnibox.lock_build();
        let urls: Vec<_> = (0..INDEXED_HISTORY)
            .map(|n| format!("https://page{n}.example/"))
            .collect();
        let index = IncrementalIndex::build(
            urls.iter().map(|url| PageRow {
                url,
                title: "",
                favicon: None,
                visits: 1,
                last_visit: 1,
            }),
            [],
        );
        drop(installed(inner, index));
        let conn =
            rusqlite::Connection::open(dir.path().join("Core").join(mobile_store::DATABASE_FILE))
                .unwrap();
        conn.execute_batch("DROP TABLE bookmarks").unwrap();
        assert!(patched(inner, &urls[..2]).is_err());
        let slot = inner.omnibox.index.read();
        assert!(
            slot.is_none(),
            "a reader can still see {} pages after the first deletion",
            slot.as_ref().unwrap().ranking.len()
        );
    }
    core.close().await.unwrap();
}

fn typed(limit: u32) -> SuggestOptions {
    SuggestOptions {
        limit,
        now_ms: 10,
        current_tab_id: None,
        current_url: None,
        prevent_inline: false,
        remote: RemoteSuggestions {
            queries: Vec::new(),
            sites: Vec::new(),
        },
    }
}

fn opening(url: &str, is_private: bool) -> mobile_store::TabAction {
    mobile_store::TabAction::Open {
        request: mobile_store::OpenRequest {
            url: url.to_owned(),
            title: None,
            origin: mobile_store::TabOrigin::Typed,
            is_private,
            after: None,
            selecting: true,
            space_id: None,
            received: None,
            pinned_key: None,
        },
    }
}

fn google() -> SearchConfig {
    SearchConfig {
        website_first: true,
        switch_to_open_tab: true,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_change_finishes_while_a_ranking_is_still_open() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(config(dir.path(), None)).await.unwrap();
    let tabs = core.tabs();
    tabs.apply(opening("https://first.example/", false), 1)
        .unwrap();
    let omnibox = core.omnibox();
    omnibox
        .suggest("first".to_owned(), typed(8), None)
        .await
        .unwrap();

    let (reached, at_ranking) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    core.inner.omnibox.pause_next_ranking(move || {
        reached.send(()).unwrap();
        released.recv().unwrap();
    });
    let ranking = {
        let omnibox = core.omnibox();
        std::thread::spawn(move || omnibox.suggest_warm("first".to_owned(), typed(8)))
    };
    at_ranking.recv().unwrap();

    let tabs_held = core.inner.store.tabs_are_locked();
    let config_held = core.inner.omnibox.config.is_locked();
    let changed_first = !tabs_held && !config_held && {
        let changing = std::thread::spawn(move || {
            tabs.apply(opening("https://second.example/", false), 2)
                .unwrap();
            omnibox.configure(google()).unwrap();
        });
        changing.join().unwrap();
        !ranking.is_finished()
    };
    release.send(()).unwrap();
    let ranked = ranking.join().unwrap().unwrap();

    assert!(!tabs_held, "a ranking holds the tabs lock");
    assert!(!config_held, "a ranking holds the search settings lock");
    assert!(changed_first);
    assert_ne!(ranked.items, Vec::new());
    assert_eq!(core.tabs().snapshot().open.len(), 2);
    core.close().await.unwrap();
}

fn copied(core: &Core) -> Arc<[RankedTab]> {
    core.inner
        .omnibox
        .ranked_tabs
        .copied_from(&core.inner.store)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typing_shares_one_copy_of_the_tabs_until_they_change() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(config(dir.path(), None)).await.unwrap();
    let tabs = core.tabs();
    tabs.apply(opening("https://first.example/", false), 1)
        .unwrap();
    let first = copied(&core);
    assert!(Arc::ptr_eq(&first, &copied(&core)));

    tabs.apply(opening("https://second.example/", false), 2)
        .unwrap();
    let second = copied(&core);
    assert_eq!(second.len(), 2);

    let private = tabs
        .apply(opening("https://private.example/", true), 3)
        .unwrap()
        .opened
        .unwrap();
    let patch = mobile_store::TabPatch {
        title: Some("Renamed".to_owned()),
        ..mobile_store::TabPatch::default()
    };
    assert!(copied(&core).iter().any(|t| t.url == private.url));
    tabs.apply(
        mobile_store::TabAction::Update {
            id: private.id,
            patch,
        },
        4,
    )
    .unwrap();
    assert!(copied(&core).iter().any(|t| t.title == "Renamed"));
    tabs.apply(mobile_store::TabAction::CloseAllPrivate, 5)
        .unwrap();
    assert_eq!(copied(&core).len(), 2);
    core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switch_to_open_tab_setting_controls_default_tab_row() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(config(dir.path(), None)).await.unwrap();
    assert_eq!(
        core.settings()
            .get(mobile_store::SettingKey::SwitchToOpenTab),
        mobile_store::SettingValue::Bool(true)
    );
    let tab = core
        .tabs()
        .apply(opening("https://example.com/", false), 1)
        .unwrap()
        .opened
        .unwrap();
    let omnibox = core.omnibox();
    omnibox.configure(google()).unwrap();
    let on = omnibox
        .suggest("example.com".to_owned(), typed(8), None)
        .await
        .unwrap();
    assert!(matches!(
        on.items.first(),
        Some(Suggestion::Page { tab_id: Some(id), .. }) if id == &tab.id
    ));

    core.settings()
        .set(
            mobile_store::SettingKey::SwitchToOpenTab,
            mobile_store::SettingValue::Bool(false),
        )
        .unwrap();
    assert_eq!(
        core.settings()
            .get(mobile_store::SettingKey::SwitchToOpenTab),
        mobile_store::SettingValue::Bool(false)
    );
    omnibox
        .configure(SearchConfig {
            switch_to_open_tab: false,
            ..google()
        })
        .unwrap();
    let off = omnibox
        .suggest("example.com".to_owned(), typed(8), None)
        .await
        .unwrap();
    assert!(matches!(
        off.items.first(),
        Some(Suggestion::Page { tab_id: None, .. })
    ));

    let plan_tab = core
        .tabs()
        .apply(opening("https://docs.example/q4", false), 2)
        .unwrap()
        .opened
        .unwrap();
    core.tabs()
        .commit_navigation(mobile_store::navigation::NavigationCommit {
            tab_id: plan_tab.id.clone(),
            navigation_id: 1,
            url: "https://docs.example/q4".to_owned(),
            title: "Quarterly plan".to_owned(),
            favicon_url: None,
            transition: mobile_store::history::Transition::Typed,
            can_go_back: false,
            can_go_forward: false,
            committed_ms: 3,
        })
        .await
        .unwrap();
    omnibox
        .configure(SearchConfig {
            website_first: false,
            switch_to_open_tab: true,
        })
        .unwrap();
    let promoted = omnibox
        .suggest("quarterly".to_owned(), typed(8), None)
        .await
        .unwrap();
    assert!(matches!(
        promoted.items.first(),
        Some(Suggestion::Page { tab_id: Some(id), .. }) if id == &plan_tab.id
    ));
    core.tabs()
        .apply(
            mobile_store::TabAction::Close {
                id: plan_tab.id.clone(),
            },
            4,
        )
        .unwrap();
    let closed = omnibox
        .suggest("quarterly".to_owned(), typed(8), None)
        .await
        .unwrap();
    assert!(matches!(
        closed.items.first(),
        Some(Suggestion::Search { .. })
    ));
    core.close().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reload_holds_the_engines_before_it_reads_which_one_is_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(config(dir.path(), None)).await.unwrap();
    let inner = &core.inner;
    std::thread::scope(|scope| {
        let choosing = inner.store.update_setting(SettingKey::SearchEngine, |_| {
            scope.spawn(|| inner.reload_engines());
            let give_up = Instant::now() + std::time::Duration::from_secs(10);
            while inner.omnibox.config.try_read().is_some() {
                assert!(Instant::now() < give_up, "the reload read the choice first");
                std::thread::yield_now();
            }
            Ok((Some(SettingValue::Text("duckduckgo".into())), ()))
        });
        choosing.unwrap();
    });
    assert_eq!(core.omnibox().current_engine().id, "duckduckgo");
    core.close().await.unwrap();
}
