use std::path::{Path, PathBuf};

use engine::{DownloadEvent, DownloadItem, Services, TabInfo};
use serde_json::Value;
use state::actions::Action;
use state::downloads::{Download, DownloadList};
use state::windows::{Popover, WindowKind};
use state::{BrowserState, WindowId};

use crate::coordinator::AppCoordinator;
use crate::counted::Counted;
use crate::events_pump::state_download;

pub const SCRATCH_DOWNLOADS: &str = "Downloads";
const SAME_BATCH_MS: f64 = 15_000.0;

pub fn unreached_new_download(
    seen_before: bool,
    download: &state::downloads::Download,
    state: &state::BrowserState,
) -> Option<&'static str> {
    if seen_before || download.state != state::downloads::DownloadState::Downloading {
        return None;
    }
    let Some(listed) = state.downloads.get(download.id.as_str()) else {
        return download
            .is_private()
            .then_some("private_downloads_dropped_at_start");
    };
    let shown = state
        .windows
        .keys()
        .any(|window| state::downloads::download_visible_in(state, listed, window));
    (!shown).then_some("downloads_started_in_no_window")
}

pub fn scratch_download_folder(
    scratch: bool,
    data_dir: Option<&Path>,
    home: Option<&Path>,
    current: &str,
) -> Option<PathBuf> {
    let data_dir = data_dir.filter(|_| scratch)?;
    let target = data_dir.join(SCRATCH_DOWNLOADS);
    if Path::new(current) == target {
        return None;
    }
    let users = home.map(|home| home.join("Downloads"));
    let unset = current.trim().is_empty();
    let in_users = users
        .as_ref()
        .is_some_and(|users| Path::new(current).starts_with(users));
    (unset || in_users).then_some(target)
}

fn panel_window(state: &BrowserState) -> Option<&WindowId> {
    state.focus_order.iter().find(|window| {
        state
            .window(window.as_str())
            .is_some_and(|w| w.kind != WindowKind::LittleArdia)
    })
}

fn little_ardia_in_front(state: &BrowserState) -> bool {
    state
        .focus_order
        .first()
        .and_then(|window| state.window(window.as_str()))
        .is_some_and(|window| window.kind == WindowKind::LittleArdia)
}

pub fn downloads_panel_opens_for(
    state: &BrowserState,
    before: Option<&Download>,
    incoming: &Download,
) -> Option<(WindowId, bool)> {
    let listed = state.downloads.get(incoming.id.as_str())?;
    let held = ui::popovers::downloads::awaits_keep(incoming)
        && !before.is_some_and(ui::popovers::downloads::awaits_keep);
    if !held && (before.is_some() || little_ardia_in_front(state)) {
        return None;
    }
    let window = panel_window(state)?;
    let chrome = &state.window(window.as_str())?.chrome;
    if chrome.popover.is_some() || !state::downloads::download_visible_in(state, listed, window) {
        return None;
    }
    Some((window.clone(), held))
}

pub fn downloads_shown(state: &BrowserState) -> std::collections::HashSet<(String, bool)> {
    let mut shown = std::collections::HashSet::new();
    for (id, window) in state.windows.iter() {
        if window.chrome.popover == Some(Popover::Downloads) {
            shown.insert((id.to_string(), false));
        }
        if state.active_tab(id.as_str()).is_some_and(|tab| {
            matches!(
                ui::InternalPage::of(&tab.url),
                Some(ui::InternalPage::Downloads)
            )
        }) {
            shown.insert((id.to_string(), true));
        }
    }
    shown
}

pub fn closes_little_on_download(
    kind: WindowKind,
    tabs_in_window: usize,
    other_windows: usize,
    info: &TabInfo,
) -> bool {
    kind == WindowKind::LittleArdia
        && tabs_in_window == 1
        && other_windows > 0
        && !info.closed
        && (info.committed_url.is_empty() || info.committed_url == "about:blank")
}

pub fn listed_items(answer: &Value) -> Vec<DownloadItem> {
    answer
        .get("downloads")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| row.is_object())
        .filter_map(|row| serde_json::from_value::<DownloadItem>(row.clone()).ok())
        .filter(|item| !item.id.is_empty())
        .collect()
}

async fn keep_downloads_in(engine: &dyn engine::BrowserEngine, dir: &str, data_dir: Option<&Path>) {
    let current = match Services::new(engine, dir).downloads().settings().await {
        Ok(settings) => settings
            .get("folder")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        Err(problem) => {
            log::warn!("a scratch profile's download folder wasn't read: {problem}");
            return;
        }
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let Some(target) = scratch_download_folder(true, data_dir, home.as_deref(), &current) else {
        return;
    };
    if let Err(problem) = std::fs::create_dir_all(&target) {
        log::warn!("the scratch download folder wasn't made: {problem}");
        return;
    }
    let folder = target.to_string_lossy().into_owned();
    if let Err(problem) = Services::new(engine, dir)
        .downloads()
        .set_settings(Some(&folder), None)
        .await
    {
        log::warn!("a scratch profile's download folder wasn't set: {problem}");
    }
}

impl AppCoordinator {
    pub(crate) fn engine_download_event(&self, event: DownloadEvent) {
        match event {
            DownloadEvent::Changed { profile, item } => {
                self.engine_download_changed(profile, *item);
            }
            DownloadEvent::Removed { id, .. } => self.engine_download_removed(id),
        }
    }

    pub(crate) fn engine_download_changed(&self, profile: Option<String>, item: DownloadItem) {
        self.engine_download_seen(profile, item, false);
    }

    pub(crate) fn engine_download_removed(&self, id: String) {
        self.little_download_removed(&id);
        let stays_without_address = self
            .store()
            .snapshot()
            .downloads
            .get(&id)
            .is_some_and(|row| row.address_cleared() && !row.is_active());
        self.dispatch_quietly(if stays_without_address {
            Action::ForgetEngineRemovals { ids: vec![id] }
        } else {
            Action::RemoveDownload { id }
        });
        self.note_downloads_without_windows();
        self.settle_little_downloads();
    }

    fn engine_download_listed(&self, profile: Option<String>, item: DownloadItem) {
        self.engine_download_seen(profile, item, true);
    }

    fn engine_download_seen(&self, profile: Option<String>, item: DownloadItem, listed: bool) {
        crate::app_icon_choice::reclaim_dock_tile();
        let engine_path = item.path.clone();
        let item = self.note_download_item(item);
        let moved_by_mover = item.path != engine_path;
        let mut download = state_download(profile, &item);
        let before = self.store().snapshot();
        let shown = before.downloads.get(&item.id).cloned();
        if let Some(saved) = shown
            .as_ref()
            .filter(|saved| keeps_saved_destination(saved, &download, moved_by_mover))
        {
            download.path.clone_from(&saved.path);
            download.filename.clone_from(&saved.filename);
        }
        keep_known_tab(shown.as_ref(), &mut download);
        let seen_before = shown.is_some() || before.downloads.has_ended(&item.id);
        self.open_if_done(&download, !listed && !seen_before);
        if !seen_before {
            self.note_little_download_listed(&download);
        }
        self.note_downloaded_file(shown.as_ref(), &mut download);
        self.dispatch_quietly(Action::UpsertDownload {
            download: Box::new(download.clone()),
        });
        if let Some(counter) =
            unreached_new_download(seen_before, &download, &self.store().snapshot())
        {
            telemetry::counts::count(counter);
        }
        if !listed {
            self.open_downloads_panel_for(shown.as_ref(), &download);
            self.forget_ended_address_in_engine(&download);
        }
        crate::library_actions::note_download_progress(
            shown.as_ref(),
            self.store().snapshot().downloads.get(&item.id),
        );
        self.note_download_for_hooks(&download);
        self.note_downloads_without_windows();
        self.settle_little_downloads();
    }

    fn forget_ended_address_in_engine(&self, download: &Download) {
        let id = download.id.as_str();
        let downloads = self.store().snapshot().downloads.clone();
        if !download.is_active()
            && downloads.get(id).is_some_and(Download::address_cleared)
            && let Some(profile) = downloads.engine_removals().get(id)
        {
            self.remove_from_engine([(profile.as_str(), id)]);
        }
    }

    pub(crate) fn open_downloads_panel_for(&self, before: Option<&Download>, incoming: &Download) {
        if self.little_page_waits_for(incoming) {
            return;
        }
        let state = self.store().snapshot();
        let joined = before.is_none() && self.joins_shown_batch(&state, incoming);
        let Some((window, held)) = downloads_panel_opens_for(&state, before, incoming) else {
            return;
        };
        if joined && !held {
            return;
        }
        let consent = crate::counted::token();
        let opened = self.dispatch_quietly(Action::SetPopover {
            window: window.clone(),
            popover: Some(Popover::Downloads),
        });
        if opened.is_some()
            && before.is_none()
            && let Some(started) = incoming.start_time
            && let Some(shown) = state.window(window.as_str())
        {
            let batches = &mut self.bridge.lock().downloads_panel_batches;
            batches.retain(|(window, _), _| state.window(window.as_str()).is_some());
            let latest = batches
                .entry((window, shown.profile_id.clone()))
                .or_insert(started);
            *latest = latest.max(started);
        }
        if opened.is_some() && held {
            telemetry::counts::add_for(consent.as_ref(), "downloads_panel_held_opens", 1);
        }
    }

    fn joins_shown_batch(&self, state: &BrowserState, incoming: &Download) -> bool {
        let Some(started) = incoming.start_time else {
            return false;
        };
        let front = panel_window(state);
        let mut joins_front = false;
        for ((window, profile), latest) in &mut self.bridge.lock().downloads_panel_batches {
            let lists_it = state
                .window(window.as_str())
                .is_some_and(|shown| shown.profile_id == *profile)
                && state::downloads::download_visible_in(state, incoming, window);
            if lists_it && (started - *latest).abs() <= SAME_BATCH_MS {
                *latest = latest.max(started);
                joins_front |= front == Some(window);
            }
        }
        joins_front
    }

    pub(crate) fn watch_engine_downloads(&self) {
        let state = self.store.snapshot();
        self.relist_when_downloads_open();
        let needs_check = {
            let bridge = self.bridge.lock();
            !bridge.downloads_relist_pending.is_empty()
                || state.profile_order.iter().any(|profile| {
                    let engine_profile = bridge.profiles.engine_of(profile);
                    let dir = bridge.profile_paths.get(profile);
                    !profile.is_incognito()
                        && engine_profile.is_some()
                        && dir
                            .and_then(|dir| bridge.downloads_watched.get(dir))
                            .copied()
                            != engine_profile
                })
        };
        if !needs_check {
            return;
        }
        for profile in state.profile_order.iter() {
            if profile.is_incognito() {
                continue;
            }
            let (Some(engine), Some(dir), Some(engine_profile)) = (
                self.engine(),
                self.service_profile_dir(profile),
                self.engine_profile(profile),
            ) else {
                continue;
            };
            let retry = self.bridge.lock().downloads_relist_pending.remove(&dir);
            if let Some(retry) = retry {
                retry.run(|()| self.list_engine_downloads(engine, dir, false));
                continue;
            }
            let heard = self
                .bridge
                .lock()
                .downloads_watched
                .insert(dir.clone(), engine_profile);
            if heard != Some(engine_profile) {
                self.list_engine_downloads(engine, dir, true);
            }
        }
    }

    fn relist_when_downloads_open(&self) {
        let shown = downloads_shown(&self.shown_state());
        let opened = {
            let mut bridge = self.bridge.lock();
            if bridge.downloads_watched.is_empty() {
                return;
            }
            let opened = shown
                .iter()
                .any(|surface| !bridge.downloads_shown.contains(surface));
            bridge.downloads_shown = shown;
            opened
        };
        if opened {
            telemetry::counts::count("downloads_relisted_on_open");
            self.relist_engine_downloads();
        }
    }

    pub(crate) fn relist_engine_downloads(&self) {
        let mut bridge = self.bridge.lock();
        let watched = bridge.downloads_watched.clone();
        bridge
            .downloads_relist_pending
            .extend(watched.into_keys().map(|dir| (dir, Counted::new(()))));
    }

    pub(crate) fn list_engine_downloads(
        &self,
        engine: std::sync::Arc<dyn engine::BrowserEngine>,
        dir: String,
        first: bool,
    ) {
        let scratch = first && self.config().scratch;
        let data_dir = self.config().data_dir.clone();
        let me = self.weak();
        self.spawn(async move {
            if scratch {
                keep_downloads_in(engine.as_ref(), &dir, data_dir.as_deref()).await;
            }
            let Some(before) = me
                .upgrade()
                .map(|app| app.store().snapshot().downloads.clone())
            else {
                return;
            };
            let answer = Services::new(engine.as_ref(), &dir)
                .downloads()
                .list()
                .await;
            let Some(me) = me.upgrade() else {
                return;
            };
            match answer {
                Ok(answer) => {
                    let after = me.store().snapshot().downloads.clone();
                    let items = listed_items(&answer);
                    let through = listed_through(&answer, &items);
                    let listed_ids: std::collections::HashSet<String> =
                        items.iter().map(|item| item.id.clone()).collect();
                    let known = rows_by_id(&after);
                    let known_before =
                        (!std::sync::Arc::ptr_eq(&before, &after)).then(|| rows_by_id(&before));
                    let mut replayed = std::collections::HashSet::new();
                    let (mut added, mut hidden) = (0, 0);
                    for item in items.into_iter().rev() {
                        let mut download = state_download(Some(dir.clone()), &item);
                        let row = known.get(item.id.as_str()).copied();
                        keep_known_tab(row, &mut download);
                        if known_before.as_ref().is_some_and(|known_before| {
                            let row_before = known_before.get(item.id.as_str()).copied();
                            changed_during_list(&before, &after, [row_before, row], &item.id)
                        }) {
                            continue;
                        }
                        if !replayed.contains(&item.id)
                            && row.is_some_and(|row| {
                                relisted_unchanged(row, &download)
                                    && (!first || me.first_listing_agrees(row, &item))
                            })
                        {
                            continue;
                        }
                        let shown = me.store().snapshot().downloads.clone();
                        let adopted = if row.is_none() && std::sync::Arc::ptr_eq(&after, &shown) {
                            shown.adopts_new_from_engine(&download)
                        } else {
                            shown.adopts_from_engine(&download)
                        };
                        if !adopted {
                            hidden += 1;
                            continue;
                        }
                        if !first && !relisted_still_applies(&shown, &item) {
                            continue;
                        }
                        if shown.get(&item.id).is_none() {
                            added += 1;
                        }
                        replayed.insert(item.id.clone());
                        me.engine_download_listed(Some(dir.clone()), item);
                    }
                    telemetry::counts::add("downloads_listed_from_engine_history", added);
                    telemetry::counts::add("downloads_hidden_from_engine_history", hidden);
                    if through.is_some() {
                        me.retry_engine_removals(&dir, &listed_ids, &before);
                    }
                    me.dispatch_quietly(Action::NoteEngineDownloadsListed(
                        state::downloads::EngineListing {
                            profile: dir,
                            through,
                            heard: listed_ids.into_iter().collect(),
                        },
                    ));
                }
                Err(problem) => {
                    log::warn!("the engine's downloads weren't listed: {problem}");
                    let mut bridge = me.bridge.lock();
                    if first {
                        bridge.downloads_watched.remove(&dir);
                    } else if bridge.downloads_watched.contains_key(&dir) {
                        bridge
                            .downloads_relist_pending
                            .entry(dir)
                            .or_insert_with(|| Counted::new(()));
                    }
                }
            }
        });
    }
}

impl crate::coordinator::Bridge {
    pub(crate) fn forget_unused_download_folders(&mut self) {
        let used: std::collections::HashSet<_> = (self.profile_paths.iter())
            .filter(|(profile, _)| !profile.is_incognito())
            .map(|(_, dir)| dir)
            .collect();
        self.downloads_watched.retain(|dir, _| used.contains(dir));
        self.downloads_relist_pending
            .retain(|dir, _| used.contains(dir));
    }

    pub(crate) fn relist_downloads_for_first_page(&mut self, page: engine::EngineProfileId) {
        let Some(profile) = crate::content_blocker::regular_profile(self, page)
            .filter(|profile| !crate::content_blocker::profile_has_page(self, *profile))
        else {
            return;
        };
        for (dir, watched) in &self.downloads_watched {
            if *watched == profile {
                self.downloads_relist_pending
                    .insert(dir.clone(), Counted::new(()));
            }
        }
    }
}

impl AppCoordinator {
    fn first_listing_agrees(&self, row: &Download, item: &DownloadItem) -> bool {
        if !row.extra.is_empty() {
            return false;
        }
        let noted = self.note_download_item(item.clone());
        noted.path == item.path || (noted.path == row.path && noted.filename == row.filename)
    }

    fn retry_engine_removals(
        &self,
        dir: &str,
        listed: &std::collections::HashSet<String>,
        asked: &DownloadList,
    ) {
        let folder = state::downloads::profile_folder_of(dir);
        let snapshot = self.store().snapshot();
        let (held, gone): (Vec<_>, Vec<_>) = snapshot
            .downloads
            .engine_removals()
            .iter()
            .filter(|(_, profile)| state::downloads::profile_folder_of(profile) == folder)
            .map(|(id, profile)| (id.clone(), profile.clone()))
            .partition(|(id, _)| listed.contains(id));
        self.remove_from_engine(
            held.iter()
                .map(|(id, profile)| (profile.as_str(), id.as_str())),
        );
        let gone: Vec<_> = gone
            .into_iter()
            .filter(|(id, profile)| asked.engine_removals().get(id) == Some(profile))
            .collect();
        if !gone.is_empty() {
            let ids = gone.into_iter().map(|(id, _)| id).collect();
            self.dispatch_quietly(Action::ForgetEngineRemovals { ids });
        }
    }
}

pub fn listed_through(answer: &Value, items: &[DownloadItem]) -> Option<f64> {
    if answer.get("historyLoaded").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    items
        .iter()
        .filter(|item| !item.off_the_record && item.state != "downloading")
        .map(|item| item.start_time)
        .filter(|start| start.is_finite() && *start > 0.0)
        .reduce(f64::max)
        .or(Some(0.0))
}

fn keeps_saved_destination(saved: &Download, listed: &Download, moved_by_mover: bool) -> bool {
    !moved_by_mover
        && !saved.is_active()
        && !listed.is_active()
        && !saved.path.is_empty()
        && saved.path != listed.path
}

pub(crate) fn names_a_tab(download: &Download) -> bool {
    download.tab.is_some_and(|tab| tab > 0)
}

fn keep_known_tab(row: Option<&Download>, download: &mut Download) {
    if let Some(row) = row
        && !names_a_tab(download)
    {
        download.tab = row.tab;
    }
}

fn relisted_unchanged(row: &Download, listed: &Download) -> bool {
    if row.is_active() || row.state != listed.state {
        return false;
    }
    let mut same = listed.clone();
    same.keep_address_cleared(Some(row));
    if keeps_saved_destination(row, listed, false) {
        same.path.clone_from(&row.path);
        same.filename.clone_from(&row.filename);
    }
    same.file.clone_from(&row.file);
    same.extra.clone_from(&row.extra);
    same == *row
}

fn rows_by_id(list: &DownloadList) -> std::collections::HashMap<&str, &Download> {
    list.items()
        .iter()
        .map(|row| (row.id.as_str(), row))
        .collect()
}

fn changed_during_list(
    before: &DownloadList,
    after: &DownloadList,
    [row_before, row_after]: [Option<&Download>; 2],
    id: &str,
) -> bool {
    row_before.map(std::ptr::from_ref) != row_after.map(std::ptr::from_ref)
        || before.was_removed(id) != after.was_removed(id)
        || before.has_ended(id) != after.has_ended(id)
}

fn relisted_still_applies(downloads: &DownloadList, item: &DownloadItem) -> bool {
    let listed_active = state::downloads::DownloadState::from_key(&item.state)
        == Some(state::downloads::DownloadState::Downloading);
    match downloads.get(&item.id) {
        Some(row) => row.is_active() || !listed_active || downloads.restored_unheard(&item.id),
        None => !downloads.was_removed(&item.id) && !downloads.has_ended(&item.id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn panel_app() -> (std::sync::Arc<AppCoordinator>, WindowId, String) {
        let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("downloads-panel"),
        ));
        let engine: std::sync::Arc<dyn engine::BrowserEngine> =
            std::sync::Arc::new(engine::MockBrowserEngine::started());
        let app = AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
        app.start();
        app.pump();
        let window = app.focused_window().expect("a window");
        app.dispatch_action(Action::FocusWindow {
            window: window.clone(),
        })
        .expect("focused");
        let state = app.store().snapshot();
        let profile =
            state.engine_profile(&state.window(window.as_str()).expect("window").profile_id);
        (app, window, profile)
    }

    fn row(id: &str, profile: &str, extra: Value) -> Download {
        let mut fields = json!({
            "id": id,
            "url": format!("https://dl.example/{id}"),
            "filename": id,
            "path": format!("/tmp/{id}"),
            "state": "downloading",
            "received": 0,
            "total": 1,
            "profile": profile,
        });
        if let (Some(fields), Some(extra)) = (fields.as_object_mut(), extra.as_object()) {
            fields.extend(extra.clone());
        }
        serde_json::from_value(fields).expect("a download row")
    }

    fn see(app: &AppCoordinator, download: Download) {
        let before = app
            .store()
            .snapshot()
            .downloads
            .get(download.id.as_str())
            .cloned();
        app.dispatch_action(Action::UpsertDownload {
            download: Box::new(download.clone()),
        })
        .expect("listed");
        app.open_downloads_panel_for(before.as_ref(), &download);
    }

    fn popover(app: &AppCoordinator, window: &WindowId) -> Option<Popover> {
        app.store()
            .snapshot()
            .window(window.as_str())
            .and_then(|w| w.chrome.popover.clone())
    }

    fn set_popover(app: &AppCoordinator, window: &WindowId, popover: Option<Popover>) {
        app.dispatch_action(Action::SetPopover {
            window: window.clone(),
            popover,
        })
        .expect("set");
    }

    #[test]
    fn a_new_download_opens_the_downloads_panel_and_an_update_doesnt_reopen_it() {
        let (app, window, profile) = panel_app();
        see(&app, row("one", &profile, json!({})));
        assert_eq!(popover(&app, &window), Some(Popover::Downloads));
        set_popover(&app, &window, None);
        see(&app, row("two", &profile, json!({})));
        assert_eq!(
            popover(&app, &window),
            Some(Popover::Downloads),
            "the second download opens it again"
        );
        set_popover(&app, &window, None);
        see(&app, row("one", &profile, json!({ "state": "finished" })));
        assert_eq!(app.store().snapshot().downloads.items().len(), 2);
        assert_eq!(
            popover(&app, &window),
            None,
            "an update to a listed download doesn't reopen it"
        );
    }

    #[test]
    fn a_batch_of_downloads_opens_the_panel_once_unless_one_needs_keep() {
        let (app, window, profile) = panel_app();
        let at = |ms: f64| json!({ "startTime": 1_800_000_000_000.0 + ms });
        see(&app, row("one", &profile, at(0.0)));
        assert_eq!(popover(&app, &window), Some(Popover::Downloads));
        set_popover(&app, &window, None);
        for (id, ms) in [("two", 1_000.0), ("three", 16_000.0), ("four", 15_500.0)] {
            see(&app, row(id, &profile, at(ms)));
            assert_eq!(popover(&app, &window), None, "{id} joins the batch");
        }
        let mut held = at(17_000.0);
        held["url"] = json!("http://dl.example/held");
        held["dangerous"] = json!(true);
        see(&app, row("held", &profile, held));
        assert_eq!(popover(&app, &window), Some(Popover::Downloads));
        set_popover(&app, &window, None);
        see(&app, row("later", &profile, at(32_001.0)));
        assert_eq!(
            popover(&app, &window),
            Some(Popover::Downloads),
            "a download after the batch opens the panel again"
        );
    }

    #[test]
    fn a_download_that_never_opened_the_panel_starts_no_batch() {
        let (app, window, profile) = panel_app();
        let at = |ms: f64| json!({ "startTime": 1_800_000_000_000.0 + ms });
        let waiting = row("waiting", &profile, at(0.0));
        app.dispatch_action(Action::UpsertDownload {
            download: Box::new(waiting.clone()),
        })
        .expect("listed");
        set_popover(&app, &window, Some(Popover::Zoom));
        see(&app, row("behind", &profile, at(4_000.0)));
        set_popover(&app, &window, None);
        see(&app, row("next", &profile, at(5_000.0)));
        assert_eq!(
            popover(&app, &window),
            Some(Popover::Downloads),
            "neither the waiting download nor the one behind Zoom showed the panel"
        );
        set_popover(&app, &window, None);
        app.open_downloads_panel_for(None, &waiting);
        assert_eq!(
            popover(&app, &window),
            None,
            "the panel already opened for this batch"
        );
    }

    #[test]
    fn each_window_keeps_its_own_batch_and_an_older_file_never_shortens_it() {
        let (app, first, profile) = panel_app();
        let at = |ms: f64| json!({ "startTime": 1_800_000_000_000.0 + ms });
        let focus = |window: &WindowId| {
            app.dispatch_action(Action::FocusWindow {
                window: window.clone(),
            })
            .expect("focused");
        };
        see(&app, row("one", &profile, at(0.0)));
        set_popover(&app, &first, None);
        see(&app, row("two", &profile, at(10_000.0)));
        let mut held = at(1_000.0);
        held["url"] = json!("http://dl.example/held");
        held["dangerous"] = json!(true);
        see(&app, row("held", &profile, held));
        assert_eq!(popover(&app, &first), Some(Popover::Downloads));
        set_popover(&app, &first, None);
        let second = app
            .dispatch_action(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            })
            .ok()
            .and_then(|outcome| outcome.window)
            .expect("a second window");
        focus(&second);
        see(&app, row("elsewhere", &profile, at(11_000.0)));
        assert_eq!(
            popover(&app, &second),
            Some(Popover::Downloads),
            "a window that never showed the batch opens its panel"
        );
        see(&app, row("away", &profile, at(22_000.0)));
        focus(&first);
        see(&app, row("three", &profile, at(36_000.0)));
        assert_eq!(
            popover(&app, &first),
            None,
            "files that start while another window is in front keep the batch going"
        );
    }

    #[test]
    fn a_download_behind_a_focused_little_ardia_opens_the_panel_only_to_ask_for_keep() {
        let (app, window, profile) = panel_app();
        let little = app
            .dispatch_action(Action::OpenWindow {
                kind: WindowKind::LittleArdia,
                profile: None,
                url: Some("https://dl.example/file.pdf".into()),
                frame: None,
            })
            .ok()
            .and_then(|outcome| outcome.window)
            .expect("Little Ardia");
        app.dispatch_action(Action::FocusWindow {
            window: little.clone(),
        })
        .expect("focused");
        see(&app, row("one", &profile, json!({})));
        assert_eq!(popover(&app, &little), None);
        assert_eq!(
            popover(&app, &window),
            None,
            "the main window doesn't show it later"
        );
        let held = json!({ "url": "http://dl.example/one", "dangerous": true });
        see(&app, row("one", &profile, held));
        assert_eq!(popover(&app, &little), None);
        assert_eq!(
            popover(&app, &window),
            Some(Popover::Downloads),
            "a file that needs Keep or Discard still asks"
        );
    }

    #[test]
    fn a_lone_blank_little_ardia_tab_closes_when_its_navigation_becomes_a_download() {
        let blank = TabInfo::default();
        let loaded = TabInfo {
            committed_url: "https://page.example/".into(),
            ..TabInfo::default()
        };
        let little = WindowKind::LittleArdia;
        assert!(closes_little_on_download(little, 1, 1, &blank));
        assert!(!closes_little_on_download(little, 1, 1, &loaded));
        assert!(!closes_little_on_download(little, 2, 1, &blank));
        assert!(!closes_little_on_download(little, 1, 0, &blank));
        assert!(!closes_little_on_download(WindowKind::Main, 1, 1, &blank));
    }

    #[test]
    fn a_download_held_for_keep_or_discard_opens_the_panel_once() {
        let _sharing = crate::telemetry::test_client::start(true);
        let on = telemetry::consent_now();
        let _ = telemetry::counts::take(on.as_ref());
        let (app, window, profile) = panel_app();
        see(&app, row("plain", &profile, json!({})));
        set_popover(&app, &window, None);
        let held = json!({ "url": "http://dl.example/plain", "dangerous": true });
        see(&app, row("plain", &profile, held.clone()));
        assert_eq!(
            popover(&app, &window),
            Some(Popover::Downloads),
            "a listed download that comes to need Keep opens the panel"
        );
        set_popover(&app, &window, None);
        let mut later = held;
        later["received"] = json!(1);
        see(&app, row("plain", &profile, later));
        assert_eq!(
            popover(&app, &window),
            None,
            "an update to the same held download doesn't reopen it"
        );
        let counts = telemetry::counts::take(on.as_ref());
        assert_eq!(
            counts
                .get("downloads_panel_held_opens")
                .and_then(|v| v.as_u64()),
            Some(1)
        );
    }

    #[test]
    fn the_panel_waits_behind_another_popover_and_other_profiles_downloads() {
        let (app, window, profile) = panel_app();
        set_popover(&app, &window, Some(Popover::Zoom));
        see(&app, row("one", &profile, json!({})));
        assert_eq!(popover(&app, &window), Some(Popover::Zoom));
        set_popover(&app, &window, None);
        see(&app, row("elsewhere", "Profile 9", json!({})));
        assert_eq!(
            popover(&app, &window),
            None,
            "a download this window doesn't list leaves it alone"
        );
        let state = app.store().snapshot();
        let fresh = row("fresh", &profile, json!({}));
        assert_eq!(
            downloads_panel_opens_for(&state, None, &fresh),
            None,
            "nothing opens for a download the list didn't take"
        );
    }

    #[test]
    fn a_scratch_instance_keeps_downloads_in_its_data_dir() {
        let data = Path::new("/tmp/scratch-data");
        let home = Path::new("/Users/someone");
        let target = Some(data.join("Downloads"));
        let pick = |scratch, current: &str| {
            scratch_download_folder(scratch, Some(data), Some(home), current)
        };
        assert_eq!(pick(true, "/Users/someone/Downloads"), target);
        assert_eq!(pick(true, "/Users/someone/Downloads/sub"), target);
        assert_eq!(pick(true, ""), target);
        assert_eq!(pick(true, "/tmp/scratch-data/Downloads"), None);
        assert_eq!(
            pick(true, "/tmp/chosen"),
            None,
            "a folder the test chose stays"
        );
        assert_eq!(
            pick(false, "/Users/someone/Downloads"),
            None,
            "an installed app is untouched"
        );
        assert_eq!(
            scratch_download_folder(true, None, Some(home), "/Users/someone/Downloads"),
            None
        );
    }

    #[test]
    fn a_delayed_download_snapshot_cannot_undo_new_progress_or_completion() {
        let mut before = DownloadList::default();
        before.upsert(row("one", "", json!({})));
        before.upsert(row("untouched", "", json!({})));
        let mut after = before.clone();
        after.upsert(row("one", "", json!({"received":1})));
        after.end("two".into());
        let changed = |id: &str| {
            let rows = [&before, &after].map(|list| rows_by_id(list).get(id).copied());
            changed_during_list(&before, &after, rows, id)
        };
        assert!(changed("one"));
        assert!(changed("two"));
        assert!(!changed("three"));
        assert!(!changed("untouched"));
    }

    #[test]
    fn only_rows_that_ended_mark_how_far_the_engine_was_listed() {
        let loaded = json!({ "historyLoaded": true, "downloads": [
            { "id": "live", "state": "downloading", "startTime": 900.0 },
            { "id": "done", "state": "finished", "startTime": 500.0 },
            { "id": "gone", "state": "cancelled", "startTime": 700.0 },
            { "id": "private", "state": "failed", "startTime": 800.0, "offTheRecord": true },
        ] });
        let items = listed_items(&loaded);
        assert_eq!(listed_through(&loaded, &items), Some(700.0));
        assert_eq!(
            listed_through(&loaded, &items[..1]),
            Some(0.0),
            "a loaded history with nothing that ended marks the start of time"
        );
        assert_eq!(listed_through(&loaded, &[]), Some(0.0));
    }

    #[test]
    fn an_ended_row_keeps_the_destination_it_was_moved_to() {
        let row = |state: &str, path: &str| -> Download {
            serde_json::from_value(
                json!({ "id": "g", "url": "https://x.example/a", "filename": "a",
                "path": path, "state": state, "received": 1.0, "total": 1.0 }),
            )
            .unwrap()
        };
        let moved = row("finished", "/home/me/Moved/a");
        assert!(keeps_saved_destination(
            &moved,
            &row("finished", "/home/me/Downloads/a"),
            false
        ));
        assert!(!keeps_saved_destination(
            &moved,
            &row("finished", "/home/me/Moved/a"),
            false
        ));
        assert!(!keeps_saved_destination(
            &moved,
            &row("downloading", "/home/me/Downloads/a"),
            false
        ));
        assert!(!keeps_saved_destination(
            &row("downloading", "/home/me/Downloads/a.crdownload"),
            &row("finished", "/home/me/Downloads/a"),
            false
        ));
        assert!(!keeps_saved_destination(
            &row("finished", ""),
            &row("finished", "/home/me/Downloads/a"),
            false
        ));
        assert!(
            !keeps_saved_destination(&row("finished", "/home/me/Downloads/a"), &moved, true),
            "a move the mover knows is newer than the saved path"
        );
    }

    #[test]
    fn a_row_keeps_its_tab_until_the_engine_names_another() {
        let of = |tab: Option<i32>| {
            let mut download = row("d1", "", json!({}));
            download.tab = tab;
            download
        };
        for (known, named, kept) in [
            (Some(5), Some(-1), Some(5)),
            (Some(5), None, Some(5)),
            (Some(5), Some(7), Some(7)),
            (Some(-1), Some(7), Some(7)),
            (None, Some(-1), None),
        ] {
            let mut download = of(named);
            keep_known_tab(Some(&of(known)), &mut download);
            assert_eq!(download.tab, kept, "{known:?} then {named:?}");
        }
        let mut new = of(Some(-1));
        keep_known_tab(None, &mut new);
        assert_eq!(new.tab, Some(-1));
    }

    #[test]
    fn a_relist_revives_a_saved_transfer_that_was_still_running() {
        let saved = |state: &str| -> Download {
            serde_json::from_value(json!({ "id": "3f2504e0-4f89-41d3-9a0c-0305e82c3301",
                "url": "https://x.example/a", "filename": "a", "path": "/home/me/Downloads/a",
                "state": state, "received": 1.0, "total": 2.0 }))
            .unwrap()
        };
        let running = listed_items(&json!({ "downloads": [
            { "id": "3f2504e0-4f89-41d3-9a0c-0305e82c3301", "state": "downloading", "startTime": 5.0 },
        ] }))
        .remove(0);
        let restored = DownloadList::from_saved(vec![saved("downloading")]);
        assert!(relisted_still_applies(&restored, &running));
        let loaded = DownloadList::from_saved(vec![saved("downloading").saved()]);
        assert!(
            relisted_still_applies(&loaded, &running),
            "the loader writes a running row as failed, and the engine still says it runs"
        );
        let finished = saved("finished");
        let mut moved = finished.clone();
        moved.path = "/moved/kept.bin".into();
        assert!(relisted_unchanged(&finished, &finished));
        assert!(
            relisted_unchanged(&moved, &finished),
            "a file Ardia moved keeps its own path, so its row is unchanged"
        );
        assert!(!relisted_unchanged(&saved("failed"), &finished));
        let active = saved("downloading");
        assert!(!relisted_unchanged(&active, &active));
        let mut seen = restored;
        seen.upsert(saved("failed"));
        assert!(
            !relisted_still_applies(&seen, &running),
            "once the engine reports it, it is no longer a placeholder"
        );
    }

    #[test]
    fn a_listing_marks_nothing_until_the_engine_says_its_history_loaded() {
        let early = json!({ "downloads": [
            { "id": "this-session", "state": "finished", "startTime": 200.0 },
        ] });
        let items = listed_items(&early);
        assert_eq!(
            listed_through(&early, &items),
            None,
            "an engine that doesn't say"
        );
        let mut loading = early;
        loading["historyLoaded"] = json!(false);
        assert_eq!(
            listed_through(&loading, &items),
            None,
            "history still loading"
        );
        loading["historyLoaded"] = json!("true");
        assert_eq!(listed_through(&loading, &items), None, "not a bool");
        loading["historyLoaded"] = json!(true);
        assert_eq!(listed_through(&loading, &items), Some(200.0));
    }

    #[test]
    fn listed_rows_become_items_and_hostile_rows_are_skipped() {
        let items = listed_items(&json!({ "downloads": [
            { "id": "d1", "filename": "a.pdf", "state": "complete" },
            { "filename": "no id" },
            "not a row",
            null,
            { "id": 7 },
        ] }));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "d1");
        assert!(listed_items(&json!({ "downloads": "x" })).is_empty());
        assert!(listed_items(&json!(null)).is_empty());
        for value in crate::control_ops::tests::shared_hostile_values() {
            let _ = listed_items(&json!({ "downloads": [value] }));
        }
    }

    type WhileListing = std::sync::Arc<parking_lot::Mutex<Option<Box<dyn FnOnce() + Send>>>>;

    struct Listing {
        app: std::sync::Arc<AppCoordinator>,
        engine: std::sync::Arc<dyn engine::BrowserEngine>,
        dir: String,
        answer: std::sync::Arc<parking_lot::Mutex<Value>>,
        while_listing: WhileListing,
        dispatches: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Listing {
        fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            let ids = || state::ids::IdGen::with_launch("listing");
            let state = (*crate::test_fixtures::fresh_store(ids()).snapshot()).clone();
            let dispatches = std::sync::Arc::new(AtomicUsize::new(0));
            let counted = dispatches.clone();
            let store = state::BrowserStore::in_memory_with_clock(state, ids(), move || {
                counted.fetch_add(1, Ordering::SeqCst);
                1_795_000_000_000
            });
            let answer = std::sync::Arc::new(parking_lot::Mutex::new(json!({ "downloads": [] })));
            let given = answer.clone();
            let while_listing = WhileListing::default();
            let meanwhile = while_listing.clone();
            let mock = engine::MockBrowserEngine::started();
            mock.set_service_handler("ac_downloads_list", move |_, _| {
                if let Some(change) = meanwhile.lock().take() {
                    change();
                }
                Ok(given.lock().clone())
            });
            let engine: std::sync::Arc<dyn engine::BrowserEngine> = std::sync::Arc::new(mock);
            let config = crate::CoordinatorConfig::default();
            let app = AppCoordinator::new(std::sync::Arc::new(store), engine.clone(), config);
            app.start();
            while app.pump().rounds > 0 {}
            let dir = app.bridge.lock().downloads_watched.keys().next().cloned();
            let dir = dir.expect("a watched profile");
            Listing {
                app,
                engine,
                dir,
                answer,
                while_listing,
                dispatches,
            }
        }

        fn list(&self) -> DownloadList {
            (*self.app.store().snapshot().downloads).clone()
        }

        fn restart_with(&self, list: &DownloadList) {
            let disk = tempfile::tempdir().expect("dir");
            let disk = state::DataDir::new(disk.path());
            state::persistence::documents::save_downloads(&disk, list).expect("saved");
            let mut state = (*self.app.store().snapshot()).clone();
            state.downloads =
                std::sync::Arc::new(state::persistence::documents::load_downloads(&disk).0);
            self.app.store().replace(state);
        }

        fn save_as_listed(&self, items: &[Value]) {
            let mut list = DownloadList::default();
            for item in listed_items(&json!({ "downloads": items })) {
                list.upsert(state_download(Some(self.dir.clone()), &item));
            }
            list.note_engine_listed(&self.dir, f64::MAX);
            self.restart_with(&list);
        }

        fn ask(&self, items: &[Value], first: bool) -> usize {
            use std::sync::atomic::Ordering;
            *self.answer.lock() = json!({ "downloads": items, "historyLoaded": true });
            self.dispatches.store(0, Ordering::SeqCst);
            self.app
                .list_engine_downloads(self.engine.clone(), self.dir.clone(), first);
            while self.app.pump().rounds > 0 {}
            self.dispatches.load(Ordering::SeqCst)
        }

        fn replay_every_row(&self, items: &[Value], first: bool) {
            let answer = json!({ "downloads": items, "historyLoaded": true });
            let items = listed_items(&answer);
            let through = listed_through(&answer, &items);
            let heard = items.iter().map(|item| item.id.clone()).collect();
            for item in items.into_iter().rev() {
                let shown = self.list();
                if shown.adopts_from_engine(&state_download(Some(self.dir.clone()), &item))
                    && (first || relisted_still_applies(&shown, &item))
                {
                    self.app
                        .engine_download_listed(Some(self.dir.clone()), item);
                }
            }
            let profile = self.dir.clone();
            self.app.dispatch_quietly(Action::NoteEngineDownloadsListed(
                state::downloads::EngineListing {
                    profile,
                    through,
                    heard,
                },
            ));
        }
    }

    #[test]
    fn a_folder_that_moves_to_a_new_engine_profile_is_listed_once_more() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let l = Listing::new();
        let old = engine::EngineProfileId::from_raw(u64::MAX).unwrap();
        l.app
            .bridge
            .lock()
            .downloads_watched
            .insert(l.dir.clone(), old);
        let watch_lists = || {
            let listed = std::sync::Arc::new(AtomicBool::new(false));
            let heard = listed.clone();
            *l.while_listing.lock() = Some(Box::new(move || heard.store(true, Ordering::SeqCst)));
            l.app.watch_engine_downloads();
            while l.app.pump().rounds > 0 {}
            listed.load(Ordering::SeqCst)
        };
        assert!(watch_lists());
        assert!(!watch_lists());
        l.app.forget_engine_profile(old);
        assert!(!watch_lists());
    }

    fn listed_row(id: &str, at: f64, state: &str) -> Value {
        json!({ "id": id, "url": format!("https://dl.example/{id}"), "filename": format!("{id}.bin"),
            "path": format!("/home/me/Downloads/{id}.bin"), "state": state, "sha256": "a".repeat(64),
            "received": 5.0, "total": 5.0, "startTime": 1_700_000_000_000.0 + at })
    }

    fn fresh_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    #[test]
    fn every_relist_keeps_the_last_live_download_transition() {
        let scene = Listing::new();
        for paused in [false, true] {
            for end in ["cancelled", "failed", "finished"] {
                check_relist(&scene, paused, end);
            }
        }
    }

    fn check_relist(scene: &Listing, paused: bool, end: &str) {
        let id = "3f2504e0-4f89-41d3-9a0c-0305e82c3301";
        let mut active = listed_row(id, 0.0, "downloading");
        active["paused"] = json!(paused);
        active["received"] = json!(2.0);
        let mut toggled = active.clone();
        toggled["paused"] = json!(!paused);
        let reports = [active.clone(), toggled, active, listed_row(id, 0.0, end)];
        let rows = reports.each_ref().map(|report| {
            let item = serde_json::from_value(report.clone()).unwrap();
            state_download(Some(scene.dir.clone()), &item)
        });
        scene.save_as_listed(&reports[..1]);
        assert!(!scene.list().get(id).unwrap().is_active());
        scene.ask(&reports[..1], true);
        let recovered = scene.app.store().snapshot();
        assert_eq!(recovered.downloads.get(id), Some(&rows[0]));
        let mut transitions: Vec<_> = rows[1..]
            .iter()
            .map(|row| Action::UpsertDownload {
                download: Box::new(row.clone()),
            })
            .collect();
        transitions.push(Action::ClearDownloads { window: None });

        for request in 0..reports.len() {
            for (captured, report) in reports.iter().enumerate().skip(request) {
                for reply in captured..=transitions.len() {
                    let store = scene.app.store().clone();
                    store.replace((*recovered).clone());
                    for action in &transitions[..request] {
                        store.dispatch(action.clone()).unwrap();
                    }
                    let pending = transitions[request..reply].to_vec();
                    *scene.while_listing.lock() = Some(Box::new(move || {
                        for action in pending {
                            store.dispatch(action).unwrap();
                        }
                    }));
                    scene.ask(std::slice::from_ref(report), false);
                    assert_eq!(
                        scene.list().get(id),
                        rows.get(reply),
                        "paused={paused} end={end} request={request} captured={captured} reply={reply}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_first_listing_replays_only_rows_the_engine_reports_differently() {
        let scene = Listing::new();
        let ids: [String; 5] = std::array::from_fn(|_| fresh_id());
        let [same, running, grown, legacy, removed] = &ids;
        let mut items: Vec<Value> = ids
            .iter()
            .enumerate()
            .map(|(at, id)| listed_row(id, at as f64, "finished"))
            .collect();
        items.extend((10..60).map(|at| listed_row(&fresh_id(), f64::from(at), "cancelled")));
        scene.save_as_listed(&items);
        let mut saved = scene.list();
        let mut old = saved.get(legacy).expect("saved").clone();
        old.extra.insert("sha256".into(), json!("old"));
        saved.upsert(old);
        saved.remove(removed);
        scene.restart_with(&saved);
        items[1]["state"] = json!("downloading");
        items[2]["received"] = json!(4.0);
        assert!(scene.list().restored_unheard(same));
        assert_eq!(
            scene.ask(&items, true),
            4,
            "three rows and the listing itself"
        );
        let list = scene.list();
        assert!(list.get(running).expect("kept").is_active());
        assert_eq!(list.get(grown).expect("kept").received, 4.0);
        assert!(list.get(legacy).expect("kept").extra.is_empty());
        assert!(list.get(removed).is_none(), "a removed row stays away");
        assert!(ids.iter().all(|id| !list.restored_unheard(id)));
        items[1]["state"] = json!("finished");
        assert_eq!(scene.ask(&items, true), 2, "the transfer that ended");
        assert_eq!(scene.ask(&items, true), 1, "nothing is left to replay");
    }

    #[test]
    fn the_first_listing_tells_the_mover_about_the_rows_it_skips() {
        let scene = Listing::new();
        let Some(mover) = scene.app.download_mover() else {
            return;
        };
        let [kept, moved] = [fresh_id(), fresh_id()];
        let items = [&kept, &moved].map(|id| listed_row(id, 0.0, "finished"));
        scene.save_as_listed(&items);
        let path = |id: &str| format!("/home/me/Downloads/{id}.bin");
        mover.remember_move(&moved, &path(&moved), "/home/me/Moved/there.bin");
        let refusal = || mover.move_download(&path(&kept), "/not/approved").reason();
        assert_eq!(refusal(), "notADownload");
        assert_eq!(scene.ask(&items, true), 2, "the moved row and the listing");
        assert!(!["notADownload", "noIdentity"].contains(&refusal()));
        let list = scene.list();
        let there = list.get(&moved).expect("kept");
        assert_eq!(there.path, "/home/me/Moved/there.bin");
        assert_eq!(scene.ask(&items, true), 1, "the row already points there");
    }

    #[test]
    fn the_mover_hears_nothing_about_a_row_that_changed_while_the_engine_listed() {
        let scene = Listing::new();
        let Some(mover) = scene.app.download_mover() else {
            return;
        };
        let id = fresh_id();
        let items = [listed_row(&id, 0.0, "finished")];
        scene.save_as_listed(&items);
        let mut changed = scene.list();
        let mut row = changed.get(&id).expect("saved").clone();
        row.url = String::new();
        changed.upsert(row);
        assert_ne!(changed.get(&id), scene.list().get(&id));
        let app = scene.app.clone();
        *scene.while_listing.lock() = Some(Box::new(move || {
            let mut state = (*app.store().snapshot()).clone();
            state.downloads = std::sync::Arc::new(changed);
            app.store().replace(state);
        }));
        assert_eq!(scene.ask(&items, true), 1, "only the listing itself");
        let path = format!("/home/me/Downloads/{id}.bin");
        let refusal = mover.move_download(&path, "/not/approved").reason();
        assert_eq!(refusal, "notADownload");
    }

    #[test]
    fn a_transfer_listed_twice_ends_as_its_last_report_says() {
        for (saved, first) in [(false, true), (true, true), (true, false)] {
            let scene = Listing::new();
            let id = fresh_id();
            let [ended, running] = ["finished", "downloading"].map(|at| listed_row(&id, 0.0, at));
            scene.save_as_listed(if saved {
                std::slice::from_ref(&ended)
            } else {
                &[]
            });
            scene.ask(&[ended, running], first);
            let list = scene.list();
            let row = list.get(&id).expect("adopted while it ran");
            assert!(!row.is_active(), "saved: {saved}, first listing: {first}");
        }
    }

    #[test]
    fn skipping_unchanged_rows_leaves_the_list_a_full_replay_would() {
        use proptest::prelude::*;
        let [skipping, replaying] = [Listing::new(), Listing::new()];
        let ids: Vec<String> = (0..6).map(|_| fresh_id()).collect();
        let ops = proptest::collection::vec((0..7_u8, 0..ids.len(), 0..4_u8), 1..40);
        let config = ProptestConfig {
            failure_persistence: None,
            rng_seed: proptest::test_runner::RngSeed::Fixed(10627),
            ..ProptestConfig::with_cases(48)
        };
        proptest!(config, |(ops in ops)| {
            for scene in [&skipping, &replaying] {
                scene.restart_with(&DownloadList::default());
            }
            let mut engine: Vec<Value> = Vec::new();
            let mut first = true;
            for (op, at, value) in ops {
                let id = &ids[at];
                let row = engine.iter().position(|row| row["id"] == json!(id));
                let states = ["finished", "cancelled", "failed", "downloading"];
                match (op, row) {
                    (0, None) => {
                        engine.push(listed_row(id, at as f64, states[usize::from(value)]));
                    }
                    (1, Some(row)) => engine[row]["received"] = json!(value),
                    (2, Some(row)) => engine[row]["state"] = json!(states[usize::from(value)]),
                    (3, _) => {
                        for scene in [&skipping, &replaying] {
                            scene.app.dispatch_quietly(Action::RemoveDownload { id: id.clone() });
                        }
                    }
                    (4, _) => {
                        skipping.ask(&engine, first);
                        replaying.replay_every_row(&engine, first);
                        first = false;
                    }
                    (5, _) => {
                        for scene in [&skipping, &replaying] {
                            scene.restart_with(&scene.list());
                        }
                        first = true;
                    }
                    (6, Some(row)) => {
                        let item = listed_items(&json!({ "downloads": [engine[row]] })).remove(0);
                        for scene in [&skipping, &replaying] {
                            let dir = Some(scene.dir.clone());
                            scene.app.engine_download_changed(dir, item.clone());
                        }
                    }
                    _ => {}
                }
                prop_assert_eq!(skipping.list(), replaying.list());
            }
        });
    }
}
