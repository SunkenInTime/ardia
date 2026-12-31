use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};

use state::actions::{Action, ProfilePatch};
use state::history::{History, HistoryEntry};
use state::model::TabPin;
use state::store::ReplaceLibraryOutcome;
use state::sync_engine::Clock;
use state::sync_engine::scope::{Adapter, ScopeOptions, ScopeState, SyncScopeArgs, sync_scope};
use state::{BrowserState, ProfileId};

use super::{MainQueue, MainThread};
use crate::adapters::data_engine::fake;
use crate::adapters::history::HistoryAdapter;
use crate::adapters::tests_support::MemoryTransport;
use crate::adapters::{self, CycleContext, CycleView, bookmarks, pinned, tabs};
use crate::growth_invariants::bookmark_tree;
use crate::host::SyncHost;
use crate::tests::{fresh_store, open_win};

const NOW: i64 = 1_795_000_000_000;
const PAGE: &str = "https://page.example/";
const BOOKMARK: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

fn cycle(cx: &CycleContext, transport: &MemoryTransport, scope: &mut ScopeState) {
    let profile = ProfileId::default_profile();
    let history = HistoryAdapter::new(cx.clone(), profile.clone()).with_clock(Arc::new(|| NOW));
    let mut list = pinned::adapters(cx, &profile, true);
    list.push(Box::new(tabs::DeviceTabsAdapter::new(cx, &profile, false)));
    list.push(bookmarks::adapter(cx, &profile));
    list.push(Box::new(history));
    let mut clock = Clock::with_clock("AAAA", None, Arc::new(|| NOW));
    for record in scope.records.values() {
        clock.observe(&record.h);
    }
    sync_scope(SyncScopeArgs {
        scope: "p:x",
        state: scope,
        transport,
        adapters: &mut list,
        clock: &mut clock,
        device: "AAAA",
        now: &|| NOW,
        options: ScopeOptions::default(),
    })
    .unwrap();
}

fn schedules() -> impl Iterator<Item = (usize, usize)> {
    (0..3).flat_map(|install| (install..3).map(move |ready| (install, ready)))
}

fn loading_session(profile: &ProfileId) -> BrowserState {
    let store = fresh_store("load");
    let win = open_win(&store, profile, Some("https://pin.example/"));
    let tab = store.snapshot().windows[&win].tab_ids[0].clone();
    store
        .dispatch(Action::SetPin {
            tab,
            pin: Some(TabPin::Row),
        })
        .unwrap();
    open_win(&store, profile, Some("https://open.example/"));
    store
        .dispatch(Action::UpdateProfile {
            profile: profile.clone(),
            patch: ProfilePatch {
                sync_tabs: Some(true),
                ..ProfilePatch::default()
            },
        })
        .unwrap();
    let mut partial = (*store.snapshot()).clone();
    let engine = partial.engine_profile(profile);
    Arc::make_mut(&mut partial.history).insert(engine.clone(), Arc::default());
    Arc::make_mut(&mut partial.bookmarks).insert(engine, Arc::new(bookmark_tree(vec![])));
    partial
}

#[test]
fn loading_between_capture_and_extraction_never_publishes_deletions() {
    let profile = ProfileId::default_profile();
    let partial = loading_session(&profile);
    let engine = partial.engine_profile(&profile);
    let history = Arc::new(History::from_entries(vec![HistoryEntry {
        url: PAGE.into(),
        title: "Page".into(),
        favicon: None,
        visits: 1,
        last_visit: NOW,
        visit_times: vec![NOW],
        earlier_visit: None,
    }]));
    let tree = Arc::new(bookmark_tree(vec![(
        BOOKMARK,
        "bar@default",
        Some(PAGE),
        "Page",
    )]));
    let mut failures = vec![];
    let mut wrong_waits = vec![];
    for (history_install, history_ready) in schedules() {
        for (tree_install, tree_ready) in schedules() {
            let (mut cx, _) = fake::context(partial.clone(), "AAAA");
            cx.memory.lock().clear();
            let store = cx.host.store().clone();
            let main = MainQueue::new(store.clone(), mpsc::channel().0, true);
            main.history_ready.store(true, Ordering::Relaxed);
            let shared: Arc<dyn MainThread> = main.clone();
            cx.host = SyncHost::new(store.clone(), Some(Arc::downgrade(&shared)), Arc::default());
            let install_history = || {
                assert_eq!(
                    store.replace_history_if_current(
                        &profile,
                        &engine,
                        partial.history_of(&profile),
                        history.clone(),
                    ),
                    ReplaceLibraryOutcome::Applied
                );
            };
            let install_bookmarks = || {
                assert_eq!(
                    store.replace_bookmarks_if_current(
                        &engine,
                        partial.bookmarks_of(&profile),
                        tree.clone(),
                    ),
                    ReplaceLibraryOutcome::Applied
                );
            };
            install_history();
            install_bookmarks();
            cx.view = CycleView::captured(&cx.host);
            let transport = MemoryTransport::default();
            let mut scope = ScopeState {
                joined: true,
                ..ScopeState::default()
            };
            cycle(&cx, &transport, &mut scope);
            for prefix in [
                adapters::HISTORY,
                adapters::BOOKMARK,
                pinned::PIN_TAB,
                pinned::open_tabs::OPEN_TAB,
                adapters::DEVICE_TABS,
            ] {
                assert!(
                    scope
                        .records
                        .iter()
                        .any(|(k, r)| k.starts_with(prefix) && !r.v.is_null()),
                    "{prefix}"
                );
            }
            store.replace(partial.clone());
            main.history_ready.store(false, Ordering::Relaxed);
            main.bookmarks_read.store(false, Ordering::Relaxed);
            for step in 0..3 {
                if step == history_install {
                    install_history();
                }
                if step == tree_install {
                    install_bookmarks();
                }
                if step == history_ready {
                    main.history_ready.store(true, Ordering::Relaxed);
                }
                if step == tree_ready {
                    main.bookmarks_read.store(true, Ordering::Relaxed);
                }
                match step {
                    0 => cx.view = CycleView::captured(&cx.host),
                    1 => {
                        cycle(&cx, &transport, &mut scope);
                        let waits = [
                            HistoryAdapter::new(cx.clone(), profile.clone()).apply_waits(),
                            bookmarks::adapter(&cx, &profile).apply_waits(),
                        ];
                        let expected = [
                            history_install > 0 || history_ready > 1,
                            tree_install > 0 || tree_ready > 1,
                        ];
                        if waits != expected {
                            wrong_waits.push((waits, expected));
                        }
                    }
                    _ => {
                        cx.view.refresh();
                        cycle(&cx, &transport, &mut scope);
                    }
                }
            }
            for (key, value) in transport.all_ops() {
                if value.is_null() {
                    failures.push((
                        (history_install, history_ready),
                        (tree_install, tree_ready),
                        key,
                    ));
                }
            }
            store.replace(partial.clone());
            cx.view.refresh();
            cycle(&cx, &transport, &mut scope);
            for key in [format!("h:{PAGE}"), format!("bm:{BOOKMARK}")] {
                assert!(scope.records[&key].v.is_null(), "{key}");
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
    assert!(wrong_waits.is_empty(), "{wrong_waits:?}");
}
