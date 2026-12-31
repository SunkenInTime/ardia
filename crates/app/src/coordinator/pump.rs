use std::cell::Cell;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::task::{Context, Poll};

use state::{Topics, Update, WindowId};
use ui::primitives::favicon::readers::IconKey;

use super::{AppCoordinator, Job, LocalTask, ShellEffect};

#[cfg(any(windows, test))]
mod first_visible;

const MAX_PUMP_ROUNDS: usize = 16;

thread_local! {
    pub(crate) static IN_NEXT_BROWSER_WINDOW: Cell<Option<Job>> =
        const { Cell::new(None) };
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PumpReport {
    pub events: usize,
    pub jobs: usize,
    pub rounds: usize,
    pub refresh: Vec<WindowId>,
    pub page: Vec<WindowId>,
    pub repaint: Vec<WindowId>,
    pub icon_changes: Vec<IconKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Touch {
    Store,
    Page,
    Repaint,
}

fn service_is_metadata(topic: engine::ServiceTopic) -> bool {
    use engine::ServiceTopic;
    matches!(
        topic,
        ServiceTopic::ExtensionsAction
            | ServiceTopic::ExtensionGrants
            | ServiceTopic::HistoryChanged
            | ServiceTopic::BookmarksChanged
            | ServiceTopic::EngineCounts
            | ServiceTopic::PagePressed
            | ServiceTopic::CliDevTools
    )
}

fn event_needs_reconcile(event: &engine::EngineEvent) -> bool {
    use engine::EngineEvent;
    match event {
        EngineEvent::Service(service) if service_is_metadata(service.topic_kind()) => false,
        EngineEvent::LoadingChanged { .. }
        | EngineEvent::NavigationStateChanged { .. }
        | EngineEvent::TitleChanged { .. }
        | EngineEvent::ShownTitleChanged { .. }
        | EngineEvent::FaviconChanged { .. }
        | EngineEvent::ThemeColorChanged { .. }
        | EngineEvent::RequestsBlocked { .. }
        | EngineEvent::SecurityChanged { .. }
        | EngineEvent::FindMatches { .. }
        | EngineEvent::PageScroll { .. }
        | EngineEvent::PageOverscroll { .. }
        | EngineEvent::StatusText { .. }
        | EngineEvent::ProgressChanged { .. }
        | EngineEvent::PageMessage { .. }
        | EngineEvent::PageQuestionShown { .. }
        | EngineEvent::TabActivated { .. } => false,
        EngineEvent::Service(service) => !service.is_tab_strip(),
        _ => true,
    }
}

fn noop_poll(task: &mut LocalTask) -> Poll<()> {
    let waker = futures::task::noop_waker();
    let mut context = Context::from_waker(&waker);
    task.as_mut().poll(&mut context)
}

#[cfg(test)]
pub(crate) struct ParkedFromHere<'a> {
    app: &'a AppCoordinator,
    earlier: Vec<LocalTask>,
}

#[cfg(test)]
impl ParkedFromHere<'_> {
    pub(crate) fn poll_earlier(&mut self) -> usize {
        self.earlier.retain_mut(|task| noop_poll(task).is_pending());
        self.earlier.len()
    }

    pub(crate) fn waiting(&self) -> usize {
        self.app.poll_parked();
        let side = self.app.side.get().expect("on the main thread");
        side.borrow().parked.len()
    }
}

impl AppCoordinator {
    pub fn set_waker(&self, waker: impl Fn() + Send + Sync + 'static) {
        *self.waker.lock() = Some(Arc::new(waker));
        self.wake();
    }

    pub fn wake(&self) {
        let waker = self.waker.lock().clone();
        if let Some(waker) = waker {
            waker();
        }
    }

    pub fn attach_spawner(&self, spawner: impl Fn(LocalTask) + 'static) {
        let Some(side) = self.side.get() else {
            log::error!("the spawner must be attached on the main thread");
            return;
        };
        let parked = {
            let mut side = side.borrow_mut();
            side.spawner = Some(Box::new(spawner));
            std::mem::take(&mut side.parked)
        };
        let side = side.borrow();
        if let Some(spawner) = side.spawner.as_ref() {
            for task in parked {
                spawner(task);
            }
        }
    }

    pub(crate) fn has_spawner(&self) -> bool {
        self.side
            .get()
            .is_some_and(|side| side.borrow().spawner.is_some())
    }

    pub(crate) fn spawn(&self, task: impl Future<Output = ()> + 'static) {
        self.spawn_under(crate::counted::token(), task);
    }

    pub(crate) fn spawn_uncounted(&self, task: impl Future<Output = ()> + 'static) {
        let Some(side) = self.side.get() else {
            log::error!("async engine work was started off the main thread and dropped");
            return;
        };
        let mut task: LocalTask = Box::pin(task);
        {
            let side = side.borrow();
            if let Some(spawner) = side.spawner.as_ref() {
                spawner(task);
                return;
            }
        }
        if noop_poll(&mut task).is_pending() {
            side.borrow_mut().parked.push(task);
        }
    }

    pub fn poll_parked(&self) -> usize {
        let Some(side) = self.side.get() else {
            return 0;
        };
        let parked = std::mem::take(&mut side.borrow_mut().parked);
        let mut still = Vec::new();
        for mut task in parked {
            if noop_poll(&mut task).is_pending() {
                still.push(task);
            }
        }
        let left = still.len();
        side.borrow_mut().parked.extend(still);
        left
    }

    #[cfg(test)]
    pub(crate) fn parked_from_here(&self) -> ParkedFromHere<'_> {
        let side = self.side.get().expect("on the main thread");
        ParkedFromHere {
            app: self,
            earlier: std::mem::take(&mut side.borrow_mut().parked),
        }
    }

    pub fn post(&self, job: impl FnOnce(&AppCoordinator) + Send + 'static) {
        self.post_under(crate::counted::token(), job);
    }

    pub(crate) fn post_deferred_activate(&self, window_id: WindowId, seq: u64) {
        self.post_effect_under(crate::counted::token(), move |app| {
            app.flush_deferred_activate(&window_id, Some(seq));
        });
    }

    pub fn queued_jobs(&self) -> usize {
        self.jobs.lock().len()
    }

    pub(crate) fn post_uncounted(&self, job: impl FnOnce(&AppCoordinator) + Send + 'static) {
        self.jobs.lock().push_back(Box::new(job));
        self.wake();
    }

    pub(crate) fn effect(&self, effect: ShellEffect) {
        self.show_held_windows_to_focus(&effect);
        self.effects.lock().push(effect);
        self.wake();
    }

    pub fn take_effects(&self) -> Vec<ShellEffect> {
        std::mem::take(&mut *self.effects.lock())
    }

    pub(crate) fn require_reconcile(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    pub(crate) fn mark_dirty(&self) {
        self.require_reconcile();
        self.wake();
    }

    pub fn menu_revision(&self) -> u64 {
        self.menu_revision.load(Ordering::Acquire)
    }

    pub fn reconcile_runs(&self) -> u64 {
        self.reconcile_runs.load(Ordering::Relaxed)
    }

    pub(crate) fn note_menu_change(&self) {
        self.menu_revision.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn icons_changed(&self, changes: impl IntoIterator<Item = IconKey>) {
        let mut pending = self.icon_changes.lock();
        let empty = pending.is_empty();
        pending.extend(changes);
        if empty && !pending.is_empty() {
            drop(pending);
            self.wake();
        }
    }

    pub(crate) fn touch(&self, window: WindowId) {
        self.touch_at_least(window, Touch::Repaint);
    }

    pub(crate) fn touch_page(&self, window: WindowId) {
        self.touch_at_least(window, Touch::Page);
    }

    fn touch_at_least(&self, window: WindowId, touch: Touch) {
        self.touched
            .lock()
            .entry(window)
            .and_modify(|noted| *noted = touch.max(*noted))
            .or_insert(touch);
    }

    pub(crate) fn note_store_update(&self, update: &Update) {
        let changed = update.changes.topics;
        if changed.intersects(Topics::WINDOWS | Topics::CHROME | Topics::TABS | Topics::LIVE) {
            let mut bridge = self.bridge.lock();
            if changed.intersects(Topics::WINDOWS | Topics::CHROME) {
                bridge
                    .pin_handoffs
                    .note_selections(update.revision, &update.state);
            }
            bridge.pin_handoffs.note_update(&update.state);
        }
        for &id in &update.changes.closed_cast_dialogs {
            if self.side.is_owner() {
                self.close_cast_dialog(id);
            } else {
                self.post(move |coordinator| coordinator.close_cast_dialog(id));
            }
        }
        {
            let mut touched = self.touched.lock();
            let tab_windows = update
                .changes
                .tabs
                .iter()
                .filter_map(|tab| update.state.tab(tab.as_str()))
                .map(|tab| &tab.window_id);
            for window in update.changes.windows.iter().chain(tab_windows) {
                touched.entry(window.clone()).or_insert(Touch::Store);
            }
        }
        let structural = update.changes.topics.intersects(
            Topics::WINDOWS
                | Topics::TABS
                | Topics::SPLITS
                | Topics::PROFILES
                | Topics::FOCUS
                | Topics::CLOSED,
        );
        let page_details = update.changes.page_details_only
            && (Topics::TABS | Topics::LIVE).contains(update.changes.topics);
        if structural && !page_details {
            self.require_reconcile();
        }
        let progress_only = update.changes.progress_only
            && (Topics::TABS | Topics::LIVE).contains(update.changes.topics);
        if !progress_only
            && update.changes.topics.intersects(
                Topics::PROFILES
                    | Topics::WINDOWS
                    | Topics::TABS
                    | Topics::GROUPS
                    | Topics::SPLITS
                    | Topics::CLOSED
                    | Topics::SETTINGS
                    | Topics::FOCUS
                    | Topics::PINS
                    | Topics::BOOKMARKS
                    | Topics::LIVE
                    | Topics::CHROME,
            )
        {
            self.note_menu_change();
        }
        let topics = update.changes.topics;
        if !progress_only {
            self.note_cli_active_tab_update(topics, update.revision);
        }
        if topics.intersects(Topics::SETTINGS) {
            self.end_requests_on_newly_excluded_sites(update);
            self.post(|coordinator| coordinator.sync_control_server());
            let everywhere = update.state.settings.block_autoplay_everywhere;
            self.post(move |coordinator| {
                coordinator
                    .bridge
                    .lock()
                    .media
                    .autoplay
                    .set_default(everywhere);
                coordinator.note_lifecycle_settings();
            });
            let hides = update.state.settings.hide_toolbar_while_scrolling;
            self.post(move |coordinator| coordinator.sync_page_scroll_direction(hides));
        }
        if topics.intersects(Topics::SETTINGS | Topics::PROFILES) {
            self.post(|coordinator| coordinator.sync_user_scripts());
        }
        self.sync_app_icon_on_update(topics);
        if topics.intersects(Topics::BOOKMARKS) && self.bookmarks_need_push(&update.state) {
            self.post(|coordinator| coordinator.push_engine_bookmarks());
        }
        if topics.intersects(Topics::TABS) {
            self.note_tabs_for_file_arms(&update.state);
            self.end_closed_handoffs();
        }
        self.wake();
    }

    pub(crate) fn after_first_windows(&self, job: impl FnOnce(&AppCoordinator) + Send + 'static) {
        self.launch_tail
            .lock()
            .push(crate::counted::Counted::new(Box::new(job)));
    }

    pub(crate) fn release_window_notices(&self) {
        self.release_approval_notices();
        if let Some(job) = IN_NEXT_BROWSER_WINDOW.take() {
            job(self);
        }
    }

    pub(crate) fn window_became_visible(&self) {
        let waiting = self.until_window_visible.lock().take();
        for job in waiting.into_iter().flatten() {
            job.run(|job| job(self));
        }
    }

    fn run_launch_tail(&self) {
        let jobs = std::mem::take(&mut *self.launch_tail.lock());
        for job in jobs {
            job.run(|job| job(self));
        }
    }

    pub fn show_windows_before_tabs(&self) {
        self.shows_windows_before_tabs
            .store(true, Ordering::Release);
    }

    pub fn open_the_front_window_last(&self) {
        self.front_window_opens_last.store(true, Ordering::Release);
    }

    pub fn is_started(&self) -> bool {
        self.started.load(Ordering::Acquire)
    }

    pub fn has_pending_work(&self) -> bool {
        !self.feed.is_idle() || !self.jobs.lock().is_empty() || self.dirty.load(Ordering::Acquire)
    }

    pub fn pump(&self) -> PumpReport {
        let mut report = PumpReport::default();
        if !self.side.is_owner() {
            return report;
        }
        let mut showing_windows = false;
        for _ in 0..MAX_PUMP_ROUNDS {
            let jobs: Vec<Job> = self.jobs.lock().drain(..).collect();
            let events = self.feed.take_counted();
            let urls = if self.is_started() {
                std::mem::take(&mut *self.pending_urls.lock())
            } else {
                Vec::new()
            };
            let dirty = self.dirty.load(Ordering::Acquire);
            if events.is_empty() && jobs.is_empty() && urls.is_empty() && !dirty {
                break;
            }
            report.rounds += 1;
            report.events += events.len();
            report.jobs += jobs.len();
            let events_need_reconcile = events
                .iter()
                .any(|event| event_needs_reconcile(event.get()));
            self.apply_counted_events(events);
            if events_need_reconcile {
                self.require_reconcile();
            }
            for job in jobs {
                job(self);
            }
            let front_incognito = (!urls.is_empty())
                .then(|| crate::links::front_incognito(&self.store.snapshot()))
                .flatten();
            for url in urls {
                self.require_reconcile();
                url.run(|pending| {
                    let arrival = crate::links::LinkArrival {
                        source: Arc::unwrap_or_clone(pending.source),
                        front_incognito: front_incognito.clone(),
                        ..Default::default()
                    };
                    self.open_url_seen(&pending.url, pending.batch, arrival)
                });
            }
            if self.take_dirty() && self.is_started() {
                self.reconcile_showing_windows_first();
            }
            if self.windows_waiting_to_show.swap(false, Ordering::AcqRel) {
                showing_windows = true;
                break;
            }
        }
        if self.is_started() && !showing_windows {
            self.run_launch_tail();
            if self.app_icon_stale.swap(false, Ordering::AcqRel) {
                self.sync_app_icon_theme();
            }
            self.tend_readers();
            self.load_engine_history();
            self.watch_engine_downloads();
            self.load_engine_bookmarks();
            crate::sync_engine::ui_bridge::engine(self);
            self.take_missing_pictures();
        }
        if self.is_started() {
            self.report_cli_active_tab_owed(showing_windows);
        }
        if self.has_pending_work() {
            self.wake();
        }
        let touched = std::mem::take(&mut *self.touched.lock());
        if self.is_started() && !showing_windows && (report.rounds > 0 || !touched.is_empty()) {
            self.offer_pages_to_other_devices();
        }
        let touched_by = |wanted: Touch| {
            touched
                .iter()
                .filter(|(_, touch)| **touch == wanted)
                .map(|(window, _)| window.clone())
                .collect()
        };
        report.page = touched_by(Touch::Page);
        report.repaint = touched_by(Touch::Repaint);
        report.refresh = touched.into_keys().collect();
        report.icon_changes = std::mem::take(&mut *self.icon_changes.lock());
        report
    }

    pub(crate) fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests {
    use state::actions::Action;

    use crate::tab_lifecycle::tests::World;

    #[test]
    fn a_store_change_refreshes_its_window_and_only_an_engine_touch_repaints_it() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(1);
        let window = world.app.store().snapshot().window_order[0].clone();
        world.app.dispatch_quietly(Action::ActivateTab {
            tab: world.hidden[0].clone(),
        });
        let report = world.app.pump();
        assert!(report.refresh.contains(&window));
        assert!(
            report.repaint.is_empty(),
            "the window's own store link redraws what the store changed"
        );
        world.app.touch(window.clone());
        let report = world.app.pump();
        assert_eq!(report.refresh, vec![window.clone()]);
        assert_eq!(report.repaint, vec![window]);
    }

    #[test]
    fn each_window_keeps_its_strongest_redraw_until_the_next_pump() {
        use super::Touch::{Page, Repaint, Store};

        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(1);
        let window = world.app.store().snapshot().window_order[0].clone();
        world.app.pump();
        let mut revision = 0;
        let requests = [None, Some(Store), Some(Page), Some(Repaint)];
        for first in requests {
            for second in requests {
                for request in [first, second].into_iter().flatten() {
                    match request {
                        Store => {
                            revision += 1;
                            world.app.dispatch_quietly(Action::RenameTab {
                                tab: world.front.clone(),
                                title: Some(format!("Title {revision}")),
                            });
                        }
                        Page => world.app.touch_page(window.clone()),
                        Repaint => world.app.touch(window.clone()),
                    }
                }
                let report = world.app.pump();
                let pair = [first, second];
                let repaint = pair.contains(&Some(Repaint));
                let page = !repaint && pair.contains(&Some(Page));
                assert_eq!(
                    report.refresh.contains(&window),
                    pair != [None, None],
                    "{pair:?}"
                );
                assert_eq!(report.page.contains(&window), page, "{pair:?}");
                assert_eq!(report.repaint.contains(&window), repaint, "{pair:?}");
                assert!(world.app.pump().refresh.is_empty(), "{pair:?}");
            }
        }
    }

    #[test]
    fn a_reconcile_takes_the_dirt_it_reads_past_so_the_pump_skips_a_second_pass() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(1);
        world.app.mark_dirty();
        let before = world.app.reconcile_runs();
        world.app.reconcile();
        assert_eq!(world.app.reconcile_runs(), before + 1);
        assert!(!world.app.take_dirty());
    }
}
