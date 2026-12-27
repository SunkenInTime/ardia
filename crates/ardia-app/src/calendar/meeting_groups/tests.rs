use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ardia_state::tab_use::TabUse;
use ardia_state::{Action, BrowserStore, GroupId, PageUpdate, TabId};
use parking_lot::Mutex;

use super::{ASK_AGAIN_MS, CLEANUP_IDLE_MS};
use crate::calendar::CalendarHub;
use crate::calendar::tests::{open_meeting_tab, setup_meeting_tabs};
use crate::live::now_ms;

const CALL: &str = "https://meet.google.com/abc-defg-hij";
const HOUR: i64 = 60 * 60_000;

struct Ended {
    _dir: tempfile::TempDir,
    hub: Arc<CalendarHub>,
    store: Arc<BrowserStore>,
    group: GroupId,
    notes: TabId,
    holding: Arc<Mutex<HashSet<TabId>>>,
    asks: Arc<AtomicUsize>,
    idle_at: i64,
}

impl Ended {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("dir");
        let (hub, store, window) = setup_meeting_tabs(dir.path());
        let now = now_ms();
        let call = open_meeting_tab(&store, &window, CALL, None);
        open_meeting_tab(&store, &window, CALL, None);
        hub.tick_meetings(now);
        let group = store
            .snapshot()
            .group_of(call.as_str())
            .expect("the meeting's group")
            .id
            .clone();
        let notes = open_meeting_tab(&store, &window, "https://notes.example/", None);
        store
            .dispatch(Action::AddToGroup {
                group: group.clone(),
                tabs: vec![notes.clone()],
            })
            .expect("the notes join the meeting");
        open_meeting_tab(&store, &window, "https://front.example/", None);
        hub.live.update(false, |s| {
            for meeting in s.meeting_groups.values_mut() {
                meeting.ended_at = Some(now);
            }
        });
        let holding: Arc<Mutex<HashSet<TabId>>> = Arc::default();
        let asks = Arc::new(AtomicUsize::new(0));
        let (held, asked) = (Arc::clone(&holding), Arc::clone(&asks));
        hub.live.set_unsaved_work_check(Arc::new(move |tabs| {
            asked.fetch_add(tabs.len(), Ordering::Relaxed);
            let held = held.lock();
            tabs.into_iter().filter(|tab| !held.contains(tab)).collect()
        }));
        Self {
            _dir: dir,
            hub,
            store,
            group,
            notes,
            holding,
            asks,
            idle_at: now_ms() + CLEANUP_IDLE_MS,
        }
    }

    fn tick(&self, after_idle: i64) -> bool {
        self.hub.tick_meetings(self.idle_at + after_idle);
        self.store.snapshot().group(self.group.as_str()).is_some()
    }

    fn asked(&self) -> usize {
        self.asks.swap(0, Ordering::Relaxed)
    }
}

#[test]
fn an_ended_meetings_group_closes_as_soon_as_it_is_idle_when_its_pages_hold_nothing() {
    let ended = Ended::new();
    assert!(ended.tick(-60_000));
    assert_eq!(ended.asked(), 0, "nobody is asked before it's idle");
    assert!(!ended.tick(0));
    assert!(ended.store.snapshot().tab(ended.notes.as_str()).is_none());
}

#[test]
fn one_page_with_unsaved_work_keeps_the_whole_meeting_group_until_it_is_done() {
    let ended = Ended::new();
    ended.holding.lock().insert(ended.notes.clone());
    assert!(ended.tick(0));
    assert_eq!(
        ended
            .store
            .snapshot()
            .group(ended.group.as_str())
            .map(|group| group.tab_ids.len()),
        Some(3)
    );
    ended.holding.lock().clear();
    assert!(ended.tick(ASK_AGAIN_MS - 1), "not asked again yet");
    assert!(!ended.tick(ASK_AGAIN_MS));
}

#[test]
fn a_kept_meeting_group_is_asked_every_five_minutes_however_often_the_timer_runs() {
    let ended = Ended::new();
    ended.holding.lock().insert(ended.notes.clone());
    for second in 0..HOUR / 1000 {
        assert!(ended.tick(second * 1000));
    }
    assert_eq!(ended.asked(), 12 * 3, "three tabs, twelve times an hour");
}

#[test]
fn a_kept_meeting_group_is_asked_again_after_the_clock_was_set_back() {
    let ended = Ended::new();
    ended.holding.lock().insert(ended.notes.clone());
    assert!(ended.tick(HOUR));
    ended.holding.lock().clear();
    assert!(!ended.tick(0));
}

#[test]
fn a_pinned_meeting_group_stays_and_is_never_asked() {
    let ended = Ended::new();
    ended
        .store
        .dispatch(Action::UpdateGroup {
            group: ended.group.clone(),
            patch: ardia_state::GroupPatch {
                pinned: Some(true),
                ..ardia_state::GroupPatch::default()
            },
        })
        .expect("the group is pinned");
    for second in 0..HOUR / 10_000 {
        assert!(ended.tick(second * 10_000));
    }
    assert_eq!(ended.asked(), 0);
}

#[test]
fn a_meeting_group_in_use_is_not_asked_and_closes_when_the_use_ends() {
    let ended = Ended::new();
    let uses = |in_use| {
        ended
            .store
            .dispatch(Action::UpdatePage {
                tab: ended.notes.clone(),
                update: PageUpdate {
                    in_use: Some(in_use),
                    ..PageUpdate::default()
                },
            })
            .expect("the page updates")
    };
    uses(TabUse::PLAYING);
    assert!(ended.tick(0));
    assert_eq!(ended.asked(), 0);
    uses(TabUse::NONE);
    assert!(!ended.tick(1000));
}
