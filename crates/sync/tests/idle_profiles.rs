use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use parking_lot::Mutex;
use state::actions::{Action, NewTab, ProfilePatch};
use state::ids::IdGen;
use state::persistence::session::{LoadOptions, SessionData};
use state::sync::{ProfileLink, SyncDoc};
use state::sync_engine::scope::{ExtractContext, ScopeState};
use state::windows::WindowKind;
use state::{BrowserState, BrowserStore, ProfileId};
use sync::adapters::pinned::{open_tabs, prepare_scope};
use sync::adapters::{CycleContext, CycleView};
use sync::host::SyncHost;

const NOW: i64 = 1_795_624_452_665;

thread_local! {
    static ALLOCATED: Cell<u64> = const { Cell::new(0) };
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATED.try_with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn allocations_of_an_idle_profile_next_to(tabs: usize) -> u64 {
    let state = BrowserState::from_session(SessionData::fresh(LoadOptions::default()), NOW);
    let ids = IdGen::with_launch("one");
    let store = Arc::new(BrowserStore::in_memory_with_clock(state, ids, || NOW));
    let busy = ProfileId::default_profile();
    let idle = ProfileId::new("idle");
    let act = |action| drop(store.dispatch(action).unwrap());
    act(Action::UpdateProfile {
        profile: busy.clone(),
        patch: ProfilePatch {
            sync_tabs: Some(true),
            ..ProfilePatch::default()
        },
    });
    act(Action::OpenWindow {
        kind: WindowKind::Main,
        profile: Some(busy.clone()),
        url: Some("https://a.example/".into()),
        frame: None,
    });
    let window = store.snapshot().window_order.iter().next().unwrap().clone();
    for n in 0..tabs {
        act(Action::NewTab {
            window: window.clone(),
            tab: NewTab {
                url: Some(format!("https://page{n}.example/")),
                background: true,
                ..NewTab::default()
            },
        });
    }
    let link = |id: &ProfileId| ProfileLink {
        sync_id: id.to_string(),
        enabled: true,
        extra: Default::default(),
    };
    let doc = SyncDoc {
        enabled: true,
        types: [("tabs".to_owned(), true)].into_iter().collect(),
        profiles: [&busy, &idle]
            .map(|id| (id.to_string(), link(id)))
            .into_iter()
            .collect(),
        ..SyncDoc::default()
    };
    let host = SyncHost::detached(store.clone());
    let cx = CycleContext {
        view: CycleView::captured(&host),
        host,
        doc: Arc::new(Mutex::new(doc)),
        device_id: "here".into(),
        device_name: "here".into(),
        app_records: Default::default(),
        memory: Default::default(),
        details: Default::default(),
        removed_profile_keys: Default::default(),
        removed_device_keys: Default::default(),
        keys: None,
    };
    let mut scope = ScopeState::default();
    let mut adapters = open_tabs::adapters(&cx, &busy);
    let built = adapters[0].extract(&ExtractContext::new(&scope, NOW));
    assert!(built.unwrap().values.len() > tabs);
    prepare_scope(&cx, &idle, &mut scope);
    let before = ALLOCATED.get();
    prepare_scope(&cx, &idle, &mut scope);
    ALLOCATED.get() - before
}

#[test]
fn an_idle_profile_costs_the_same_next_to_a_profile_with_many_tabs() {
    let few = allocations_of_an_idle_profile_next_to(10);
    assert_eq!(allocations_of_an_idle_profile_next_to(500), few);
}
