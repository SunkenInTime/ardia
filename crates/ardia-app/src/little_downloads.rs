use std::collections::HashSet;
use std::time::Duration;

use ardia_engine::{EngineEvent, EngineTabId};
use ardia_state::actions::Action;
use ardia_state::downloads::{Download, DownloadState};
use ardia_state::store::now_ms;
use ardia_state::windows::WindowKind;
use ardia_state::{BrowserState, DownloadId, TabId};

use crate::coordinator::AppCoordinator;
use crate::counted::Counted;
use crate::download_watch::{closes_little_on_download, names_a_tab};

const UNLISTED_WAIT: Duration = Duration::from_secs(30);
const LAST_LOOK: Duration = Duration::from_secs(5);
const LATEST_NEWS_MS: f64 = 600_000.0;

pub(crate) struct LittleDownload {
    tab: i32,
    before_load: HashSet<DownloadId>,
    urls: [String; 2],
    since: f64,
    private: bool,
    overdue: bool,
    removed: bool,
}

#[derive(Default)]
pub(crate) struct LittlePageDownloads {
    tab: i32,
    before_load: HashSet<DownloadId>,
    unlisted: bool,
    owed: u32,
}

#[derive(Clone, Debug, PartialEq)]
enum Place {
    Unlisted,
    Asking,
    Decided(Box<Download>),
}

fn could_have_started(opened_at: f64, noted_at: f64) -> f64 {
    opened_at.max(noted_at - LATEST_NEWS_MS)
}

fn is_of_tab(download: &Download, tab: i32) -> bool {
    names_a_tab(download) && download.tab == Some(tab)
}

impl LittleDownload {
    fn is(&self, download: &Download) -> bool {
        if download.tab.is_some() {
            return is_of_tab(download, self.tab) && !self.before_load.contains(&download.id);
        }
        self.urls
            .iter()
            .any(|url| !url.is_empty() && *url == download.url)
            && download.start_time.is_some_and(|at| at >= self.since)
    }

    fn place(&self, state: &BrowserState) -> Place {
        let mut place = Place::Unlisted;
        for download in state.downloads.items() {
            let its_own = self.is(download);
            if (its_own || is_of_tab(download, self.tab))
                && download.state == DownloadState::Downloading
                && download.path.is_empty()
            {
                return Place::Asking;
            }
            if its_own {
                place = Place::Decided(Box::new(download.clone()));
            }
        }
        place
    }
}

impl AppCoordinator {
    fn little_tab_to_close(&self, engine_tab: EngineTabId) -> Option<(TabId, i32)> {
        let tab = self.state_tab(engine_tab)?;
        let state = self.store().snapshot();
        let window = state.tab(tab.as_str())?.window_id.clone();
        let kind = state.window(window.as_str())?.kind;
        let tabs = state
            .tabs
            .values()
            .filter(|other| other.window_id == window)
            .count();
        let others = state
            .windows
            .values()
            .filter(|other| other.kind != WindowKind::LittleArdia)
            .count();
        let info = self.engine()?.tab_info(engine_tab).ok()?;
        closes_little_on_download(kind, tabs, others, &info).then_some((tab, info.tab_id))
    }

    pub(crate) fn note_little_page_event(&self, event: &EngineEvent) {
        match event {
            EngineEvent::LoadingChanged { tab, loading: true } => self.little_page_loads(*tab),
            EngineEvent::TabRemoved { tab, .. } => {
                self.bridge.lock().little_page_downloads.remove(tab);
            }
            _ => {}
        }
    }

    fn little_page_loads(&self, engine_tab: EngineTabId) {
        let state = self.store().snapshot();
        let is_little = self
            .state_tab(engine_tab)
            .and_then(|tab| state.tab(tab.as_str()))
            .and_then(|tab| state.window(tab.window_id.as_str()))
            .is_some_and(|window| window.kind == WindowKind::LittleArdia);
        if !is_little {
            return;
        }
        let Some(info) = self
            .engine()
            .and_then(|engine| engine.tab_info(engine_tab).ok())
        else {
            return;
        };
        let before_load = state
            .downloads
            .items()
            .iter()
            .filter(|download| is_of_tab(download, info.tab_id))
            .map(|download| download.id.clone())
            .collect();
        let mut bridge = self.bridge.lock();
        bridge.little_downloads.remove(&engine_tab);
        let page = bridge.little_page_downloads.entry(engine_tab).or_default();
        page.tab = info.tab_id;
        page.before_load = before_load;
        page.owed += u32::from(std::mem::take(&mut page.unlisted));
    }

    fn little_page_awaits_listing(&self, engine_tab: EngineTabId) {
        let state = self.store().snapshot();
        if let Some(page) = self
            .bridge
            .lock()
            .little_page_downloads
            .get_mut(&engine_tab)
        {
            page.unlisted = !state.downloads.items().iter().any(|download| {
                is_of_tab(download, page.tab) && !page.before_load.contains(&download.id)
            });
        }
    }

    pub(crate) fn note_little_download_listed(&self, download: &Download) {
        let mut bridge = self.bridge.lock();
        let bridge = &mut *bridge;
        let Some((engine_tab, page)) = bridge
            .little_page_downloads
            .iter_mut()
            .find(|(_, page)| is_of_tab(download, page.tab))
        else {
            return;
        };
        if page.owed == 0 {
            page.unlisted = false;
            return;
        }
        page.owed -= 1;
        page.before_load.insert(download.id.clone());
        if let Some(waiting) = bridge.little_downloads.get_mut(engine_tab) {
            waiting.get_mut().before_load.insert(download.id.clone());
        }
    }

    pub(crate) fn little_page_became_download(&self, engine_tab: EngineTabId, url: String) {
        self.little_page_awaits_listing(engine_tab);
        let Some((tab, tab_id)) = self.little_tab_to_close(engine_tab) else {
            return;
        };
        let state = self.store().snapshot();
        let Some(page) = state.tab(tab.as_str()) else {
            return;
        };
        let mut bridge = self.bridge.lock();
        let before_load = bridge
            .little_page_downloads
            .get(&engine_tab)
            .map(|page| page.before_load.clone())
            .unwrap_or_default();
        let download = LittleDownload {
            tab: tab_id,
            before_load,
            urls: [url, page.url.clone()],
            since: could_have_started(page.created_at as f64, now_ms() as f64),
            private: page.profile_id.is_incognito(),
            overdue: false,
            removed: false,
        };
        bridge
            .little_downloads
            .insert(engine_tab, Counted::new(download));
        drop(bridge);
        self.later_under(
            "ardia-little-download",
            crate::counted::token(),
            UNLISTED_WAIT,
            move |me| me.look_again_for_little_download(engine_tab),
        );
        self.settle_little_download(engine_tab);
    }

    pub(crate) fn settle_little_downloads(&self) {
        let waiting: Vec<EngineTabId> = self
            .bridge
            .lock()
            .little_downloads
            .keys()
            .copied()
            .collect();
        for engine_tab in waiting {
            self.settle_little_download(engine_tab);
        }
    }

    fn look_again_for_little_download(&self, engine_tab: EngineTabId) {
        if !self
            .bridge
            .lock()
            .little_downloads
            .contains_key(&engine_tab)
        {
            return;
        }
        self.relist_engine_downloads();
        self.watch_engine_downloads();
        self.later_under(
            "ardia-little-download",
            crate::counted::token(),
            LAST_LOOK,
            move |me| me.little_download_is_overdue(engine_tab),
        );
    }

    fn little_download_is_overdue(&self, engine_tab: EngineTabId) {
        if let Some(waiting) = self.bridge.lock().little_downloads.get_mut(&engine_tab) {
            waiting.get_mut().overdue = true;
        }
        self.settle_little_download(engine_tab);
    }

    fn settle_little_download(&self, engine_tab: EngineTabId) {
        let state = self.store().snapshot();
        let (place, closes_unlisted) = {
            let bridge = self.bridge.lock();
            let Some(waiting) = bridge.little_downloads.get(&engine_tab) else {
                return;
            };
            let waiting = waiting.get();
            (
                waiting.place(&state),
                waiting.removed || (waiting.overdue && !waiting.private),
            )
        };
        if place == Place::Asking || (place == Place::Unlisted && !closes_unlisted) {
            return;
        }
        let Some(waiting) = self.bridge.lock().little_downloads.remove(&engine_tab) else {
            return;
        };
        waiting.run(|_| {
            if let Some((tab, _)) = self.little_tab_to_close(engine_tab) {
                ardia_telemetry::counts::count("little_ardia_download_closed_window");
                self.dispatch_quietly(Action::CloseTabs {
                    tabs: vec![tab],
                    last_closes_window: true,
                });
            }
            if let Place::Decided(download) = place
                && ardia_ui::popovers::downloads::awaits_keep(&download)
            {
                self.open_downloads_panel_for(None, &download);
            }
        });
    }

    pub(crate) fn little_download_removed(&self, id: &str) {
        let state = self.store().snapshot();
        let Some(download) = state.downloads.get(id).filter(|row| names_a_tab(row)) else {
            return;
        };
        for waiting in self.bridge.lock().little_downloads.values_mut() {
            let waiting = waiting.get_mut();
            waiting.removed |= waiting.is(download);
        }
    }

    pub(crate) fn little_page_waits_for(&self, download: &Download) -> bool {
        self.bridge
            .lock()
            .little_downloads
            .values()
            .any(|waiting| waiting.get().is(download))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ardia_engine::{
        BrowserEngine, DownloadEvent, DownloadItem, EngineEvent, MockBrowserEngine,
    };
    use ardia_state::WindowId;
    use ardia_state::windows::Popover;

    use super::*;

    fn now() -> f64 {
        now_ms() as f64
    }

    const LINK: &str = "https://dl.example/file.pdf";

    struct Scene {
        app: Arc<AppCoordinator>,
        engine: Arc<MockBrowserEngine>,
        main: WindowId,
        little: WindowId,
        page: EngineTabId,
    }

    fn open_little(app: &AppCoordinator, engine: &MockBrowserEngine) -> (WindowId, EngineTabId) {
        let little = app
            .dispatch_action(Action::OpenWindow {
                kind: WindowKind::LittleArdia,
                profile: None,
                url: Some(LINK.into()),
                frame: None,
            })
            .ok()
            .and_then(|outcome| outcome.window)
            .expect("Little Ardia");
        app.pump();
        let state = app.store().snapshot();
        let tab = state
            .tabs
            .values()
            .find(|tab| tab.window_id == little)
            .expect("its tab")
            .id
            .clone();
        let page = app.engine_tab(&tab).expect("its page");
        engine.set_committed_page(page, "about:blank").unwrap();
        app.pump();
        (little, page)
    }

    fn scene() -> Scene {
        let store = Arc::new(crate::test_fixtures::fresh_store(
            ardia_state::ids::IdGen::with_launch("little-downloads"),
        ));
        let engine = Arc::new(MockBrowserEngine::started());
        let app = AppCoordinator::new(store, engine.clone(), crate::CoordinatorConfig::default());
        app.start();
        app.pump();
        let main = app.focused_window().expect("a window");
        let (little, page) = open_little(&app, &engine);
        Scene {
            app,
            engine,
            main,
            little,
            page,
        }
    }

    impl Scene {
        fn became_download(&self) {
            self.page_became_download(self.page);
        }

        fn loads(&self, url: &str) {
            self.engine
                .load_url(self.page, url, true)
                .expect("a new load");
            self.engine
                .set_committed_page(self.page, "about:blank")
                .unwrap();
            self.app.pump();
        }

        fn page_became_download(&self, tab: EngineTabId) {
            self.engine.emit(EngineEvent::NavigationBecameDownload {
                tab,
                url: LINK.into(),
            });
            self.app.pump();
        }

        fn tab_of(&self, page: EngineTabId) -> Option<i32> {
            Some(self.engine.tab_info(page).expect("a page").tab_id)
        }

        fn download(&self, id: &str, path: &str, state: &str, start_time: f64) {
            self.download_from(None, LINK, id, path, state, start_time);
        }

        fn downloading(&self, tab: Option<i32>, id: &str, path: &str) {
            self.download_from(tab, LINK, id, path, "downloading", now());
        }

        fn download_from(
            &self,
            tab: Option<i32>,
            url: &str,
            id: &str,
            path: &str,
            state: &str,
            start_time: f64,
        ) {
            self.engine
                .emit(EngineEvent::Download(DownloadEvent::Changed {
                    profile: None,
                    item: Box::new(DownloadItem {
                        id: id.into(),
                        url: url.into(),
                        path: path.into(),
                        state: state.into(),
                        start_time,
                        tab,
                        ..DownloadItem::default()
                    }),
                }));
            self.app.pump();
        }

        fn remove(&self, id: &str) {
            self.engine
                .emit(EngineEvent::Download(DownloadEvent::Removed {
                    profile: None,
                    id: id.into(),
                    off_the_record: false,
                }));
            self.app.pump();
        }

        fn little_is_open(&self) -> bool {
            self.is_open(&self.little)
        }

        fn is_open(&self, window: &WindowId) -> bool {
            self.app
                .store()
                .snapshot()
                .window(window.as_str())
                .is_some()
        }

        fn popover(&self) -> Option<Popover> {
            self.app
                .store()
                .snapshot()
                .window(self.main.as_str())
                .and_then(|window| window.chrome.popover.clone())
        }
    }

    #[test]
    fn little_ardia_stays_until_the_person_said_where_to_save() {
        let _scope = crate::control_scope::ControlScope::isolated();
        for (path, state) in [
            ("/tmp/file.pdf", "downloading"),
            ("", "cancelled"),
            ("", "failed"),
        ] {
            let s = scene();
            s.became_download();
            assert!(s.little_is_open(), "the question may not have been asked");
            s.download("d1", "", "downloading", now());
            assert!(s.little_is_open(), "its page must be there to ask");
            assert_eq!(s.popover(), None, "nothing covers the question");
            s.app.little_download_is_overdue(s.page);
            assert!(s.little_is_open(), "a question has no time limit");
            s.download("d1", path, state, now());
            assert!(!s.little_is_open(), "{state} with path {path:?}");
        }
    }

    #[test]
    fn little_ardia_closes_at_once_when_nothing_is_asked() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        s.download("d1", "/tmp/file.pdf", "downloading", now());
        s.became_download();
        assert!(!s.little_is_open());
        assert_eq!(s.popover(), None, "the main window doesn't show it later");
    }

    #[test]
    fn a_little_ardia_download_that_needs_keep_opens_the_panel_in_the_main_window() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        s.became_download();
        s.engine.emit(EngineEvent::Download(DownloadEvent::Changed {
            profile: None,
            item: Box::new(DownloadItem {
                id: "d1".into(),
                url: LINK.into(),
                path: "/tmp/file.dmg".into(),
                state: "downloading".into(),
                start_time: now(),
                dangerous: true,
                ..DownloadItem::default()
            }),
        }));
        s.app.pump();
        assert!(!s.little_is_open());
        assert_eq!(s.popover(), Some(Popover::Downloads));
    }

    #[test]
    fn an_older_download_of_the_same_link_answers_nothing() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        s.download("old", "/tmp/file.pdf", "finished", now() - 60_000.0);
        s.became_download();
        assert!(s.little_is_open());
        s.download("d1", "", "downloading", now());
        assert!(s.little_is_open());
        s.download("d1", "/tmp/file (1).pdf", "downloading", now());
        assert!(!s.little_is_open());
    }

    #[test]
    fn little_ardia_closes_after_a_while_when_no_download_is_listed() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        s.became_download();
        assert!(s.little_is_open());
        s.app.little_download_is_overdue(s.page);
        assert!(!s.little_is_open());
        assert!(s.app.bridge.lock().little_downloads.is_empty());
    }

    #[test]
    fn little_ardia_closes_when_its_question_is_removed_from_the_list() {
        let _scope = crate::control_scope::ControlScope::isolated();
        for (tab_is_known, removed_before_the_wait_ends) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let s = scene();
            let tab = s.tab_of(s.page).filter(|_| tab_is_known);
            s.became_download();
            s.downloading(tab, "d1", "");
            if !removed_before_the_wait_ends {
                s.app.little_download_is_overdue(s.page);
                assert!(s.little_is_open(), "the question is still open");
            }
            s.remove("d1");
            if removed_before_the_wait_ends && !tab_is_known {
                assert!(s.little_is_open(), "it may be another page's download");
                s.app.little_download_is_overdue(s.page);
            }
            assert!(!s.little_is_open());
            assert!(s.app.bridge.lock().little_downloads.is_empty());
        }
    }

    #[test]
    fn the_same_link_opened_twice_keeps_each_window_on_its_own_download() {
        let _scope = crate::control_scope::ControlScope::isolated();
        for second_asks_first in [false, true] {
            let s = scene();
            let (other, other_page) = open_little(&s.app, &s.engine);
            let (tab, other_tab) = (s.tab_of(s.page), s.tab_of(other_page));
            s.became_download();
            s.page_became_download(other_page);
            s.downloading(tab, "d1", "");
            if second_asks_first {
                s.downloading(other_tab, "d2", "");
            }
            assert!(s.little_is_open() && s.is_open(&other));
            s.downloading(tab, "d1", "/tmp/file.pdf");
            assert!(!s.little_is_open(), "its own question was answered");
            assert!(s.is_open(&other), "its own question wasn't");
            s.downloading(Some(-1), "d1", "/tmp/file.pdf");
            let state = s.app.store().snapshot();
            assert_eq!(state.downloads.get("d1").expect("listed").tab, tab);
            s.downloading(other_tab, "d2", "");
            assert!(s.is_open(&other));
            s.downloading(other_tab, "d2", "/tmp/file (1).pdf");
            assert!(!s.is_open(&other));
        }
    }

    enum Earlier {
        Saved,
        Removed,
        Asking,
        Late,
    }

    fn page_downloads_twice(link: &str, earlier: Earlier) {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        let tab = s.tab_of(s.page);
        let act = |action: Action| {
            s.app.dispatch_action(action).expect("a window change");
            s.app.pump();
        };
        act(Action::CloseWindow {
            window: s.main.clone(),
        });
        s.became_download();
        let saved = matches!(earlier, Earlier::Saved);
        let late = matches!(earlier, Earlier::Late);
        if !late {
            s.downloading(tab, "d1", if saved { "/tmp/file.pdf" } else { "" });
        }
        assert!(s.little_is_open(), "it is the only window");
        act(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        });
        s.loads(link);
        s.became_download();
        if late {
            s.downloading(tab, "d1", "/tmp/file.pdf");
        }
        assert!(s.little_is_open(), "only the earlier download is listed");
        if matches!(earlier, Earlier::Removed) {
            s.remove("d1");
            assert!(s.little_is_open(), "only the earlier download is gone");
        }
        let second = |path: &str| {
            s.download_from(tab, link, "d2", path, "downloading", now());
        };
        second("");
        s.app.little_download_is_overdue(s.page);
        assert!(s.little_is_open(), "the question is still open");
        second("/tmp/second.pdf");
        if matches!(earlier, Earlier::Asking) {
            assert!(s.little_is_open(), "closing would cancel the earlier one");
            s.downloading(tab, "d1", "/tmp/file.pdf");
        }
        assert!(!s.little_is_open());
        s.app.pump();
        assert!(s.app.bridge.lock().little_page_downloads.is_empty());
    }

    #[test]
    fn the_same_link_again_in_one_page_waits_for_its_own_download() {
        page_downloads_twice(LINK, Earlier::Saved);
    }

    #[test]
    fn another_link_in_one_page_waits_for_its_own_download() {
        page_downloads_twice("https://dl.example/other.zip", Earlier::Saved);
    }

    #[test]
    fn an_earlier_download_the_engine_removes_closes_nothing() {
        page_downloads_twice(LINK, Earlier::Removed);
    }

    #[test]
    fn an_earlier_open_question_keeps_little_ardia_open() {
        page_downloads_twice(LINK, Earlier::Asking);
    }

    #[test]
    fn an_earlier_download_listed_after_the_next_load_closes_nothing() {
        page_downloads_twice(LINK, Earlier::Late);
        page_downloads_twice("https://dl.example/other.zip", Earlier::Late);
    }

    #[test]
    fn an_earlier_download_that_never_lists_only_delays_the_close() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        let tab = s.tab_of(s.page);
        s.became_download();
        s.loads(LINK);
        s.became_download();
        s.downloading(tab, "d2", "");
        s.app.little_download_is_overdue(s.page);
        assert!(s.little_is_open(), "the question is still open");
        s.downloading(tab, "d2", "/tmp/file.pdf");
        assert!(!s.little_is_open());
    }

    #[test]
    fn a_new_load_ends_the_wait_for_the_earlier_download() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        let tab = s.tab_of(s.page);
        s.became_download();
        s.downloading(tab, "d1", "");
        s.loads(LINK);
        s.downloading(tab, "d1", "/tmp/file.pdf");
        assert!(s.little_is_open(), "the page is loading something else");
        s.became_download();
        assert!(s.little_is_open());
        s.downloading(tab, "d2", "/tmp/file (1).pdf");
        assert!(!s.little_is_open());
    }

    #[test]
    fn a_redirected_link_is_known_by_its_tab() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        let from = |path: &str| {
            let first = "https://short.example/f";
            s.download_from(s.tab_of(s.page), first, "d1", path, "downloading", now());
        };
        s.became_download();
        from("");
        s.app.little_download_is_overdue(s.page);
        assert!(s.little_is_open(), "the question is still open");
        from("/tmp/file.pdf");
        assert!(!s.little_is_open());
    }

    #[test]
    fn a_download_without_a_page_answers_nothing() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        s.became_download();
        s.downloading(Some(-1), "d1", "/tmp/file.pdf");
        assert!(s.little_is_open());
    }

    #[test]
    fn a_page_that_loads_afterwards_keeps_little_ardia_open() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        s.became_download();
        s.download("d1", "", "downloading", now());
        s.engine
            .set_committed_page(s.page, "https://dl.example/thanks")
            .unwrap();
        s.app.pump();
        s.app.little_download_is_overdue(s.page);
        s.download("d1", "/tmp/file.pdf", "downloading", now());
        assert!(s.little_is_open());
        assert!(s.app.bridge.lock().little_downloads.is_empty());
    }

    #[test]
    fn a_download_listed_only_after_the_wait_still_asks() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        s.became_download();
        s.app.look_again_for_little_download(s.page);
        assert!(s.little_is_open(), "the engine is asked once more first");
        s.download("d1", "", "downloading", now());
        s.app.little_download_is_overdue(s.page);
        assert!(s.little_is_open());
        s.download("d1", "/tmp/file.pdf", "downloading", now());
        assert!(!s.little_is_open());
    }

    #[test]
    fn a_download_counts_from_when_its_link_was_opened() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        let state = s.app.store().snapshot();
        let opened = state
            .tabs
            .values()
            .find(|tab| tab.window_id == s.little)
            .expect("its tab")
            .created_at as f64;
        s.became_download();
        let since = s
            .app
            .bridge
            .lock()
            .little_downloads
            .get(&s.page)
            .expect("a waiting download")
            .get()
            .since;
        assert_eq!(since, opened);
        assert_eq!(could_have_started(1_000.0, 20_000.0), 1_000.0);
        assert_eq!(
            could_have_started(1_000.0, LATEST_NEWS_MS * 9.0),
            LATEST_NEWS_MS * 8.0
        );
    }

    #[test]
    fn no_time_limit_closes_a_private_page() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let s = scene();
        s.became_download();
        s.app
            .bridge
            .lock()
            .little_downloads
            .get_mut(&s.page)
            .expect("a waiting download")
            .get_mut()
            .private = true;
        s.app.little_download_is_overdue(s.page);
        assert!(s.little_is_open());
        let tab = s.tab_of(s.page);
        s.downloading(tab, "d1", "");
        s.app
            .dispatch_quietly(Action::RemoveDownload { id: "d1".into() });
        s.app.settle_little_downloads();
        assert!(s.little_is_open(), "only the list let go of it");
        s.downloading(tab, "d1", "");
        s.remove("d1");
        assert!(!s.little_is_open(), "the engine let go of it");
    }
}
