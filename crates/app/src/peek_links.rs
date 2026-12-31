use std::sync::Arc;
use std::time::{Duration, Instant};

use engine::{BrowserEngine, EngineError, EngineTabId, LinkActivation, PageMessage};
use serde_json::{Value, json};
use state::settings::{PeekModifier, SplitLinkModifier};
use state::splits::SplitSide;
use state::windows::WindowKind;
use state::{Action, BrowserState, TabId};

use crate::coordinator::AppCoordinator;

pub(crate) mod open_pages;

pub const GESTURE_LIFETIME: Duration = Duration::from_secs(10);
pub const MAX_PEEK_URL: usize = 8192;
pub const ENGINE_LINK_TOPIC: &str = "tab.openWindow";

pub const KEY_SHIFT: u8 = 1;
pub const KEY_OPTION: u8 = 1 << 1;
pub const KEY_COMMAND: u8 = 1 << 2;
pub const KEY_CONTROL: u8 = 1 << 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseUp {
    pub at: Option<Instant>,
    pub keys: u8,
    pub seq: u64,
    pub used: u64,
    pub pressed_since: bool,
}

static MOUSE: crate::control_scope::PerScope<MouseUp> = crate::control_scope::PerScope::new();

pub fn note_mouse_down() {
    crate::link_clicks::note_input(Instant::now());
    MOUSE.with(|mouse| mouse.pressed_since = true);
}

pub fn last_mouse_up() -> MouseUp {
    MOUSE.with(|mouse| *mouse)
}

pub fn spend_mouse_up() {
    spend_mouse_up_of(None);
}

pub(crate) fn spend_mouse_up_of(click: Option<u64>) {
    MOUSE.with(|mouse| {
        if click.is_none_or(|seq| mouse.seq == seq) {
            mouse.used = mouse.seq;
            mouse.at = None;
        }
    });
}

pub fn note_mouse_up(keys: u8, at: Instant) {
    crate::link_clicks::note_input(at);
    MOUSE.with(|mouse| {
        mouse.at = Some(at);
        mouse.keys = keys;
        mouse.seq += 1;
        mouse.pressed_since = false;
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkAction {
    Peek,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineLinkOpen {
    Link(LinkAction),
    Window,
    Background,
    Private,
}

pub fn engine_link_open(data: &Value) -> Option<(EngineLinkOpen, String)> {
    if data.get("adoptId").is_some() || data.get("linkWait").is_some() {
        return None;
    }
    if data.get("userGesture").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let url = data.get("url").and_then(Value::as_str)?;
    let disposition = data.get("disposition").and_then(Value::as_str)?;
    if disposition == "incognito" {
        return private_link_url(url).then(|| (EngineLinkOpen::Private, url.to_owned()));
    }
    if url.len() > MAX_PEEK_URL || !web_url(url) {
        return None;
    }
    let open = match disposition {
        "peek" => EngineLinkOpen::Link(LinkAction::Peek),
        "split" => EngineLinkOpen::Link(LinkAction::Split),
        "window" => EngineLinkOpen::Window,
        "background" => EngineLinkOpen::Background,
        _ => return None,
    };
    Some((open, url.to_owned()))
}

fn private_link_url(url: &str) -> bool {
    let file = url
        .get(..7)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file://"));
    (file || web_url(url)) && crate::links::is_openable(url)
}

pub fn link_keys(state: &BrowserState) -> (&'static str, &'static str) {
    (
        peek_key(state.settings.peek_modifier),
        split_key(state.settings.split_link_modifier()),
    )
}

pub fn key_flags(key: &str) -> u8 {
    match key {
        "alt" => KEY_OPTION,
        "shift" => KEY_SHIFT,
        "altShift" => KEY_OPTION | KEY_SHIFT,
        "altMeta" => KEY_OPTION | KEY_COMMAND,
        _ => 0,
    }
}

pub fn peek_key(modifier: PeekModifier) -> &'static str {
    match modifier {
        PeekModifier::Alt => "alt",
        PeekModifier::Shift => "shift",
        PeekModifier::Off => "off",
    }
}

pub fn split_key(modifier: SplitLinkModifier) -> &'static str {
    match modifier {
        SplitLinkModifier::Alt => "alt",
        SplitLinkModifier::AltShift => "altShift",
    }
}

pub fn link_action(key: &str, peek: &str, split: &str) -> Option<LinkAction> {
    if key_flags(key) == 0 {
        return None;
    }
    if key == peek {
        return Some(LinkAction::Peek);
    }
    if key == "altShift" || key == "altMeta" || key == split {
        return Some(LinkAction::Split);
    }
    None
}

pub fn peeks_other_sites(state: &BrowserState, tab: &TabId) -> bool {
    state.settings.peek_links_to_other_sites
        && state.tab(tab.as_str()).is_some_and(|t| t.pin.is_some())
}

pub fn peek_test_hooks() -> bool {
    std::env::var_os("ARDIA_TEST_INPUT").is_some_and(|v| v == "1")
}

pub fn peek_tracing() -> bool {
    std::env::var_os("ARDIA_PEEK_TRACE").is_some()
}

pub fn peek_config(state: &BrowserState, tab: &TabId) -> String {
    json!({
        "modifier": peek_key(state.settings.peek_modifier),
        "split": split_key(state.settings.split_link_modifier()),
        "trace": peek_tracing(),
        "otherSites": peeks_other_sites(state, tab),
    })
    .to_string()
}

pub fn refusal(mouse: &MouseUp, flag: u8, now: Instant) -> Option<&'static str> {
    let Some(at) = mouse.at else {
        return Some("no left mouse-up yet");
    };
    if mouse.seq == mouse.used {
        return Some("that mouse-up already opened a peek");
    }
    if mouse.pressed_since {
        return Some("the mouse was pressed again since that mouse-up");
    }
    if now.saturating_duration_since(at) > GESTURE_LIFETIME {
        return Some("the last mouse-up is too old");
    }
    if mouse.keys != flag {
        return Some("the mouse-up's keys aren't the page's key alone");
    }
    None
}

pub(crate) fn web_url(url: &str) -> bool {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

pub fn click_px(data: &Value, main: bool) -> Option<[f32; 2]> {
    if !main {
        return None;
    }
    let at = |key: &str| {
        data.get(key)
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map(|v| v as f32)
    };
    Some([at("x")?, at("y")?])
}

pub fn decide(
    state: &BrowserState,
    tab: &TabId,
    data: &Value,
    main: bool,
    mouse: &MouseUp,
    now: Instant,
) -> Result<(LinkAction, String), &'static str> {
    let url = data
        .get("url")
        .and_then(Value::as_str)
        .filter(|u| u.len() <= MAX_PEEK_URL)
        .ok_or("no url")?;
    let key = data.get("key").and_then(Value::as_str).unwrap_or_default();
    let other_site = key == "site";
    let action = if other_site {
        peeks_other_sites(state, tab).then_some(LinkAction::Peek)
    } else {
        link_action(
            key,
            peek_key(state.settings.peek_modifier),
            split_key(state.settings.split_link_modifier()),
        )
    }
    .ok_or("that key opens nothing now")?;
    if other_site && !main {
        return Err("only the page itself peeks links to other sites");
    }
    if !web_url(url) {
        return Err("not http(s)");
    }
    if !other_site
        && !peek_test_hooks()
        && let Some(reason) = refusal(mouse, key_flags(key), now)
    {
        return Err(reason);
    }
    Ok((action, url.to_owned()))
}

static WATCHING_MOUSE: std::sync::Once = std::sync::Once::new();

pub fn watch_mouse() {
    WATCHING_MOUSE.call_once(crate::platform::peek_links::install);
}

pub fn watching_mouse() -> bool {
    WATCHING_MOUSE.is_completed()
}

impl AppCoordinator {
    pub fn peek_page_message(&self, engine_tab: EngineTabId, message: &PageMessage) -> bool {
        if self.pointer_holds.lock().note(engine_tab, message) {
            return true;
        }
        match message.kind.as_str() {
            "hello" | "peekHello" => {
                watch_mouse();
                self.answer_page_link_keys(engine_tab, message);
                message.kind == "peekHello"
            }
            "peek" => {
                self.peek_link(engine_tab, message);
                true
            }
            "peekTrace" => {
                log::debug!("peek trace {}", message.json);
                true
            }
            _ => false,
        }
    }

    fn peek_link(&self, engine_tab: EngineTabId, message: &PageMessage) {
        let Some(tab) = self.state_tab(engine_tab) else {
            return;
        };
        let Some(data) = message.data() else {
            return;
        };
        let state = self.store.snapshot();
        let mouse = MOUSE.with(|mouse| *mouse);
        let (action, url) = match decide(
            &state,
            &tab,
            &data,
            message.main_frame,
            &mouse,
            Instant::now(),
        ) {
            Ok(decided) => decided,
            Err(reason) => {
                log::debug!("a peek was refused: {reason}");
                return;
            }
        };
        if data.get("key").and_then(Value::as_str) != Some("site") {
            MOUSE.with(|held| held.used = held.seq);
        }
        self.open_link(tab, action, url, click_px(&data, message.main_frame));
    }

    pub(crate) fn apply_link_keys(&self, state: &BrowserState, engine: &Arc<dyn BrowserEngine>) {
        let keys = link_keys(state);
        if self.bridge.lock().link_keys_applied == Some(keys) {
            return;
        }
        match engine.set_link_keys(keys.0, keys.1) {
            Ok(()) | Err(EngineError::Unsupported(_)) => {
                self.bridge.lock().link_keys_applied = Some(keys);
            }
            Err(problem) => log::debug!("the engine didn't take the link peek keys: {problem}"),
        }
    }

    pub(crate) fn apply_pages_peeking_other_sites(
        &self,
        state: &BrowserState,
        engine: &Arc<dyn BrowserEngine>,
    ) {
        let mut pages: Vec<EngineTabId> = state
            .tabs
            .keys()
            .filter(|tab| peeks_other_sites(state, tab))
            .filter_map(|tab| self.engine_tab(tab))
            .collect();
        pages.sort_unstable_by_key(|page| page.get());
        if self.bridge.lock().pages_peeking_other_sites == pages {
            return;
        }
        match engine.set_pages_peeking_other_sites(&pages) {
            Ok(()) | Err(EngineError::Unsupported(_)) => {
                self.bridge.lock().pages_peeking_other_sites = pages;
            }
            Err(problem) => {
                log::debug!("the engine didn't take the pages that peek other sites: {problem}");
            }
        }
    }

    pub(crate) fn engine_link_opened(&self, payload: &Value) {
        let Some(engine_tab) = payload
            .get("tab")
            .and_then(Value::as_u64)
            .and_then(EngineTabId::from_raw)
        else {
            return;
        };
        let data = payload.get("data");
        let click = data
            .and_then(|data| data.get("pixelPoint"))
            .and_then(|point| click_px(point, true));
        let Some((open, url)) = data.and_then(engine_link_open) else {
            log::debug!("{engine_tab} asked for a window this app doesn't open from a link");
            return;
        };
        let Some(tab) = self.state_tab(engine_tab) else {
            return;
        };
        match open {
            EngineLinkOpen::Link(LinkAction::Split) if !self.in_front(&tab) => {
                log::debug!("{tab} isn't in front any more, so its split link is dropped");
            }
            EngineLinkOpen::Link(action) => self.open_link(tab, action, url, click),
            EngineLinkOpen::Window => self.open_link_window(&tab, url),
            EngineLinkOpen::Background => self.open_link_background(&tab, url),
            EngineLinkOpen::Private => {
                if let Some(listed) = self.store.snapshot().tab(tab.as_str()) {
                    self.open_private_link(listed.profile_id.suggestion_source(), url);
                }
            }
        }
    }

    fn in_front(&self, tab: &TabId) -> bool {
        let state = self.store.snapshot();
        state
            .tab(tab.as_str())
            .is_some_and(|listed| state.tab_is_active_or_peek(listed.window_id.as_str(), tab))
    }

    fn open_link_window(&self, tab: &TabId, url: String) {
        let state = self.store.snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let kind = match state.window(listed.window_id.as_str()).map(|w| w.kind) {
            Some(WindowKind::Incognito) => WindowKind::Incognito,
            _ => WindowKind::Main,
        };
        let profile = if listed.profile_id.is_incognito() {
            listed.profile_id.incognito_original()
        } else {
            listed.profile_id.clone()
        };
        let action = match listed.container_id.clone() {
            Some(container) if kind == WindowKind::Main => Action::OpenInContainer {
                profile,
                container: Some(container),
                window: None,
                url: Some(url),
                new_window: true,
            },
            _ => Action::OpenWindow {
                kind,
                profile: Some(profile),
                url: Some(url),
                frame: None,
            },
        };
        if let Err(problem) = self.dispatch_action(action) {
            log::debug!("a link didn't open in a new window: {problem}");
        }
    }

    pub(crate) fn open_popup_private_link(&self, profile: engine::EngineProfileId, url: String) {
        if let Some(owner) = self.engine_profiles.owner(profile) {
            self.open_private_link(owner.original().clone(), url);
        }
    }

    fn open_private_link(&self, profile: state::ProfileId, url: String) {
        let state = self.shown_state();
        if !private_link_url(&url) || !state.profiles.contains_key(&profile) {
            return;
        }
        let open = state
            .focus_order
            .iter()
            .chain(state.window_order.iter())
            .filter_map(|id| state.windows.get(id))
            .find(|w| {
                w.kind == WindowKind::Incognito
                    && w.profile_id.incognito_original() == profile
                    && !self
                        .engine_windows
                        .left(&w.id)
                        .is_some_and(|id| self.closing_engine_windows.contains_key(&id))
            });
        let Some(private) = open else {
            if let Err(problem) = self.dispatch_action(Action::OpenWindow {
                kind: WindowKind::Incognito,
                profile: Some(profile),
                url: Some(url),
                frame: None,
            }) {
                log::warn!("a link didn't open in a new private window: {problem}");
            }
            return;
        };
        match self.dispatch_action(Action::NewTab {
            window: private.id.clone(),
            tab: state::actions::NewTab {
                url: Some(url),
                profile: Some(private.profile_id.clone()),
                require_profile: Some(private.profile_id.clone()),
                ..state::actions::NewTab::default()
            },
        }) {
            Ok(_) => self.focus_existing_link_window(private.id.clone(), LinkActivation::Normal),
            Err(problem) => log::warn!("a link didn't open in the private window: {problem}"),
        }
    }

    fn open_link_background(&self, tab: &TabId, url: String) {
        let Some((window, profile)) = self
            .store
            .snapshot()
            .tab(tab.as_str())
            .map(|listed| (listed.window_id.clone(), listed.profile_id.clone()))
        else {
            return;
        };
        if let Err(problem) = self.dispatch_action(Action::NewTab {
            window,
            tab: state::actions::NewTab {
                url: Some(url),
                profile: Some(profile.clone()),
                require_profile: Some(profile),
                opener: Some(tab.clone()),
                background: true,
                ..state::actions::NewTab::default()
            },
        }) {
            log::debug!("a link didn't open in a background tab: {problem}");
        }
    }

    pub(crate) fn open_link(
        &self,
        tab: TabId,
        action: LinkAction,
        url: String,
        click_px: Option<[f32; 2]>,
    ) {
        let state = self.store.snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let window = listed.window_id.clone();
        let little = state
            .window(window.as_str())
            .is_some_and(|w| w.kind == WindowKind::LittleArdia);
        let in_peek = listed.live.peek;
        match action {
            LinkAction::Split => {
                if let Err(problem) = self.dispatch_action(Action::OpenSplitPane {
                    window: window.clone(),
                    side: SplitSide::Right,
                    url: Some(url.clone()),
                }) {
                    log::debug!("a split link opens in its own tab: {problem}");
                    ui::UiHost::send(self, ui::HostCommand::Navigate(window, tab, url));
                }
            }
            LinkAction::Peek if little || in_peek => {
                ui::UiHost::send(self, ui::HostCommand::Navigate(window, tab, url));
            }
            LinkAction::Peek => {
                let action = match click_px {
                    Some(click_px) => Action::OpenPeekAt {
                        window,
                        url,
                        source: Some(tab),
                        click_px,
                    },
                    None => Action::OpenPeek {
                        window,
                        url,
                        source: Some(tab),
                    },
                };
                if let Err(problem) = self.dispatch_action(action) {
                    log::debug!("a peek didn't open: {problem}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_noted_in_one_test_scope_is_not_spent_by_another() {
        let mine = crate::control_scope::ControlScope::fresh();
        let theirs = crate::control_scope::ControlScope::fresh();
        let at = Instant::now();
        mine.run(|| note_mouse_up(0, at));
        theirs.run(|| {
            note_mouse_up(KEY_COMMAND, at);
            spend_mouse_up();
            note_mouse_down();
        });
        let seen = mine.run(last_mouse_up);
        assert_eq!(
            seen.at,
            Some(at),
            "another scope's spend left this click alone"
        );
        assert_eq!(seen.keys, 0);
        assert!(!seen.pressed_since);
        let untouched = crate::control_scope::ControlScope::fresh();
        assert!(mine.run(|| crate::link_clicks::since_input(at).is_some()));
        assert!(
            !untouched.run(|| crate::link_clicks::since_input(at).is_some()),
            "input noted in one scope isn't seen in another"
        );
    }

    #[test]
    fn page_presses_are_watched_from_start_without_waiting_for_a_chromium_page() {
        use std::sync::Arc;

        use engine::{BrowserEngine, MockBrowserEngine};

        let store = Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("page-press-watch"),
        ));
        let engine: Arc<dyn BrowserEngine> = Arc::new(MockBrowserEngine::started());
        let app = AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
        app.start();
        assert!(watching_mouse());
    }

    #[test]
    fn the_engines_link_requests_decode_only_for_web_links_it_opens_from_a_click() {
        let asked = |disposition: &str| json!({ "url": "https://example.com/next", "disposition": disposition, "userGesture": true });
        let url = "https://example.com/next".to_owned();
        assert_eq!(
            engine_link_open(&asked("peek")),
            Some((EngineLinkOpen::Link(LinkAction::Peek), url.clone()))
        );
        assert_eq!(
            engine_link_open(&asked("split")),
            Some((EngineLinkOpen::Link(LinkAction::Split), url.clone()))
        );
        assert_eq!(
            engine_link_open(&asked("window")),
            Some((EngineLinkOpen::Window, url.clone()))
        );
        assert_eq!(
            engine_link_open(&asked("background")),
            Some((EngineLinkOpen::Background, url))
        );
        assert_eq!(engine_link_open(&asked("current")), None);
        assert_eq!(
            engine_link_open(
                &json!({ "url": "https://example.com/next", "disposition": "peek", "userGesture": false })
            ),
            None,
            "a page can't open a peek without a click"
        );
        assert_eq!(
            engine_link_open(
                &json!({ "url": "https://example.com/next", "disposition": "background" })
            ),
            None,
            "a request that doesn't say it came from a click opens nothing"
        );
        assert_eq!(
            engine_link_open(
                &json!({ "url": "https://example.com/", "disposition": "background", "adoptId": "tab:4" })
            ),
            None,
            "an opened tab is offered to the app on its own"
        );
        assert_eq!(
            engine_link_open(
                &json!({ "url": "https://example.com/", "disposition": "current", "linkWait": "w" })
            ),
            None
        );
        assert_eq!(
            engine_link_open(&json!({ "url": "file:///c:/x", "disposition": "peek" })),
            None
        );
        assert_eq!(
            engine_link_open(
                &json!({ "url": format!("https://example.com/{}", "a".repeat(MAX_PEEK_URL)), "disposition": "peek" })
            ),
            None
        );
    }

    struct Live {
        app: std::sync::Arc<AppCoordinator>,
        engine: std::sync::Arc<engine::MockBrowserEngine>,
        window: state::WindowId,
        tab: TabId,
    }

    impl Live {
        fn new(launch: &str) -> Self {
            use engine::MockBrowserEngine;

            let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
                state::ids::IdGen::with_launch(launch),
            ));
            let engine = std::sync::Arc::new(MockBrowserEngine::started());
            let shared: std::sync::Arc<dyn BrowserEngine> = engine.clone();
            let app = AppCoordinator::new(store, shared, crate::CoordinatorConfig::default());
            app.set_waker(|| {});
            app.start();
            let window = app.store().snapshot().window_order[0].clone();
            let tab = app
                .store()
                .dispatch(Action::NewTab {
                    window: window.clone(),
                    tab: state::actions::NewTab {
                        url: Some("https://source.example/".into()),
                        ..state::actions::NewTab::default()
                    },
                })
                .expect("a tab")
                .tab
                .expect("its id");
            let live = Live {
                app,
                engine,
                window,
                tab,
            };
            live.pump();
            live
        }

        fn pump(&self) {
            crate::test_fixtures::settle(&self.app);
        }

        fn engine_asks(&self, disposition: &str, url: &str) {
            self.engine_asks_from(&self.tab, disposition, url);
        }

        fn open(&self, action: Action) -> state::actions::Outcome {
            let outcome = self.app.store().dispatch(action).expect("it opens");
            self.pump();
            outcome
        }

        fn engine_asks_from(&self, source: &TabId, disposition: &str, url: &str) {
            self.engine_sends(source, json!({ "url": url, "disposition": disposition, "userGesture": true, "site": false, "point": { "x": 4.0, "y": 5.0 } }));
        }

        fn engine_sends(&self, source: &TabId, data: Value) {
            let engine_tab = self.app.engine_tab(source).expect("the source tab is live");
            self.engine
                .emit(engine::EngineEvent::Service(engine::ServiceEvent {
                    topic: ENGINE_LINK_TOPIC.into(),
                    profile: None,
                    off_the_record: false,
                    payload: json!({
                        "tab": engine_tab.get(),
                        "data": data
                    }),
                }));
            self.pump();
        }
    }

    #[test]
    fn linux_shift_clicks_open_peeks_that_escape_closes_without_adding_tabs() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let live = Live::new("engine-peek");
        let window = live.window.as_str();
        let engine_window = live.app.engine_window(&live.window).expect("engine window");
        let before = live.app.store().snapshot();
        let sidebar = &before.window(window).unwrap().tab_ids;
        let clicks: [Value; 2] =
            serde_json::from_str(include_str!("../tests/fixtures/peek-clicks.json")).unwrap();
        for data in clicks {
            live.engine_sends(&live.tab, data.clone());
            let state = live.app.store().snapshot();
            let peek = state.shown_peek(window).expect("Peek over the source tab");
            assert_eq!(peek.source_tab_id.as_ref(), Some(&live.tab));
            assert_eq!(
                state.shown_page(window).unwrap().url,
                data["url"].as_str().unwrap()
            );
            assert_eq!(&state.window(window).unwrap().tab_ids, sidebar);
            assert!(live.app.handle_unclaimed_escape(engine_window));
            live.pump();
            let closed = live.app.store().snapshot();
            assert!(closed.window(window).unwrap().chrome.peek.is_none());
            assert!(closed.tab(peek.tab_id.as_str()).is_none());
            assert_eq!(&closed.window(window).unwrap().tab_ids, sidebar);
            let source = closed.shown_page(window).unwrap();
            assert_eq!(source.id, live.tab);
            assert_eq!(source.url, "https://source.example/");
        }
    }

    #[test]
    fn a_peek_the_desktop_engine_opens_starts_from_the_click_in_window_pixels() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let live = Live::new("engine-peek-click");
        for (sent, kept) in [
            (Some(json!({ "x": 240.0, "y": 96.5 })), Some([240.0, 96.5])),
            (Some(json!({ "x": -4.0, "y": 96.5 })), None),
            (None, None),
        ] {
            let mut data = json!({ "url": "https://example.com/peeked", "disposition": "peek", "userGesture": true, "point": { "x": 160.0, "y": 64.0 } });
            if let Some(sent) = sent {
                data["pixelPoint"] = sent;
            }
            live.engine_sends(&live.tab, data);
            let state = live.app.store().snapshot();
            let peek = state
                .window(live.window.as_str())
                .and_then(|w| w.chrome.peek.clone())
                .expect("a peek");
            assert_eq!(peek.click_px, kept);
        }
    }

    #[test]
    fn the_desktop_engines_split_and_background_link_requests_open_where_asked() {
        let live = Live::new("engine-split");
        let before = live.app.store().snapshot().tabs.len();
        live.engine_asks("background", "https://example.com/behind");
        let state = live.app.store().snapshot();
        assert_eq!(state.tabs.len(), before + 1);
        assert!(
            state
                .tabs
                .values()
                .any(|t| t.url == "https://example.com/behind")
        );
        assert_eq!(
            state.active_tab(live.window.as_str()).map(|t| t.id.clone()),
            Some(live.tab.clone()),
            "a background link leaves its page in front"
        );
        live.engine_asks("split", "https://example.com/beside");
        let state = live.app.store().snapshot();
        assert!(
            state.split_of(live.tab.as_str()).is_some(),
            "the split link opened beside its page"
        );
        assert!(
            state
                .window(live.window.as_str())
                .is_some_and(|w| w.chrome.peek.is_none())
        );
    }

    #[test]
    fn a_tab_the_engine_offers_on_its_own_opens_nothing_more_from_its_window_request() {
        let live = Live::new("engine-offer");
        let before = live.app.store().snapshot().tabs.len();
        let engine_tab = live.app.engine_tab(&live.tab).expect("live");
        live.engine
            .emit(engine::EngineEvent::Service(engine::ServiceEvent {
                topic: ENGINE_LINK_TOPIC.into(),
                profile: None,
                off_the_record: false,
                payload: json!({
                    "tab": engine_tab.get(),
                    "data": { "url": "https://example.com/offered", "disposition": "background", "adoptId": "tab:9", "profile": "" }
                }),
            }));
        live.pump();
        let state = live.app.store().snapshot();
        assert_eq!(state.tabs.len(), before);
        assert!(
            state
                .window(live.window.as_str())
                .is_some_and(|w| w.chrome.peek.is_none())
        );
    }

    fn has_url(state: &BrowserState, url: &str) -> bool {
        state.tabs.values().any(|t| t.url == url)
    }

    #[test]
    fn a_private_window_link_opens_a_private_window_of_its_own_profile_whoever_was_last_active() {
        let live = Live::new("engine-private");
        let personal = live.app.store().snapshot().profile_order[0].clone();
        let private = live
            .open(Action::OpenWindow {
                kind: WindowKind::Incognito,
                profile: Some(personal.clone()),
                url: Some("https://private.example/".into()),
                frame: None,
            })
            .window
            .expect("a private window");
        let private_tab = live
            .app
            .store()
            .snapshot()
            .active_tab(private.as_str())
            .map(|t| t.id.clone())
            .expect("its tab");
        let work = live
            .open(Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .profile
            .expect("a profile");
        live.open(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(work.clone()),
            url: Some("https://work.example/".into()),
            frame: None,
        });
        assert_eq!(live.app.store().snapshot().last_active_profile(), work);
        live.app
            .open_link_window(&private_tab, "https://example.com/private-next".into());
        live.pump();
        let state = live.app.store().snapshot();
        let opened: Vec<_> = state
            .windows
            .values()
            .filter(|w| w.kind == WindowKind::Incognito && w.id != private)
            .collect();
        assert_eq!(opened.len(), 1, "one new private window");
        assert_eq!(
            opened[0].profile_id.incognito_original(),
            personal,
            "it keeps the private window's own profile, not the last active one"
        );
    }

    fn private_windows(state: &BrowserState) -> Vec<&state::windows::BrowserWindow> {
        state
            .windows
            .values()
            .filter(|w| w.kind == WindowKind::Incognito)
            .map(|w| w.as_ref())
            .collect()
    }

    fn page_urls(state: &BrowserState, window: &state::WindowId) -> Vec<String> {
        state
            .window(window.as_str())
            .into_iter()
            .flat_map(|w| w.tab_ids.iter())
            .filter_map(|tab| state.tab(tab.as_str()))
            .map(|tab| tab.url.clone())
            .collect()
    }

    #[test]
    fn open_link_in_incognito_opens_a_focused_private_window_and_the_next_link_joins_it() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let live = Live::new("engine-private-link");
        let personal = live.app.store().snapshot().profile_order[0].clone();
        live.engine_asks("incognito", "https://example.com/first");
        let state = live.app.store().snapshot();
        let private = private_windows(&state);
        assert_eq!(private.len(), 1, "a private window opened");
        let private = private[0].id.clone();
        assert_eq!(
            state
                .window(private.as_str())
                .map(|w| w.profile_id.incognito_original()),
            Some(personal)
        );
        assert_eq!(
            page_urls(&state, &private),
            ["https://example.com/first".to_owned()]
        );
        assert_eq!(state.focus_order.first(), Some(&private));
        assert_eq!(
            state.tab(live.tab.as_str()).map(|t| t.url.as_str()),
            Some("https://source.example/")
        );

        live.open(Action::FocusWindow {
            window: live.window.clone(),
        });
        live.app.take_effects();
        live.engine_asks("incognito", "file:///tmp/second%20page.html");
        let state = live.app.store().snapshot();
        assert_eq!(private_windows(&state).len(), 1, "no second private window");
        assert_eq!(
            page_urls(&state, &private),
            [
                "https://example.com/first".to_owned(),
                "file:///tmp/second%20page.html".to_owned()
            ]
        );
        assert_eq!(
            state.active_tab(private.as_str()).map(|t| t.url.as_str()),
            Some("file:///tmp/second%20page.html")
        );
        assert_eq!(state.focus_order.first(), Some(&private));
        assert!(
            live.app.take_effects().iter().any(|effect| matches!(
                effect,
                crate::coordinator::ShellEffect::FocusWindow { window } if *window == private
            )),
            "the private window comes to the front"
        );
    }

    #[test]
    fn a_private_link_opens_web_and_file_addresses_of_any_length_and_nothing_else() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let live = Live::new("engine-private-link-kinds");
        for refused in [
            "javascript:alert(1)",
            "data:text/html,hi",
            "chrome://settings/",
            "https://example.com/\nsecond-line",
        ] {
            live.engine_asks("incognito", refused);
        }
        live.engine_sends(
            &live.tab,
            json!({ "url": "https://example.com/unasked", "disposition": "incognito" }),
        );
        assert!(private_windows(&live.app.store().snapshot()).is_empty());
        let long = format!("https://example.com/{}", "a".repeat(MAX_PEEK_URL));
        live.engine_asks("incognito", &long);
        let state = live.app.store().snapshot();
        let private = private_windows(&state);
        assert_eq!(private.len(), 1);
        assert_eq!(page_urls(&state, &private[0].id), [long]);
    }

    #[test]
    fn a_private_link_never_joins_another_profiles_private_window() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let live = Live::new("engine-private-link-profile");
        let personal = live.app.store().snapshot().profile_order[0].clone();
        let work = live
            .open(Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .profile
            .expect("a profile");
        let other = live
            .open(Action::OpenWindow {
                kind: WindowKind::Incognito,
                profile: Some(work),
                url: Some("https://work.example/".into()),
                frame: None,
            })
            .window
            .expect("work's private window");
        live.engine_asks("incognito", "https://example.com/mine");
        let state = live.app.store().snapshot();
        let mine: Vec<_> = private_windows(&state)
            .into_iter()
            .filter(|w| w.id != other)
            .collect();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].profile_id.incognito_original(), personal);
        assert_eq!(
            page_urls(&state, &other),
            ["https://work.example/".to_owned()]
        );
    }

    #[test]
    fn a_private_link_from_a_popup_keeps_its_profile_when_another_is_in_front() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let live = Live::new("engine-private-link-popup");
        let work = live
            .open(Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .profile
            .unwrap();
        live.open(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: Some(work.clone()),
            url: Some("https://work.example/".into()),
            frame: None,
        });
        let source = live.app.engine_profile(&work).unwrap();
        live.open(Action::FocusWindow {
            window: live.window.clone(),
        });
        assert_ne!(live.app.store().snapshot().last_active_profile(), work);
        for (profile, url) in [
            (
                engine::EngineProfileId::from_raw(4_000_000).unwrap(),
                "https://example.com/unknown",
            ),
            (source, "javascript:alert(1)"),
            (source, "https://example.com/from-popup"),
        ] {
            live.engine.emit(engine::EngineEvent::PrivateLinkRequested {
                profile,
                url: url.into(),
            });
            live.pump();
        }
        let state = live.app.store().snapshot();
        let private = private_windows(&state);
        assert_eq!(private.len(), 1);
        assert_eq!(private[0].profile_id.incognito_original(), work);
        assert_eq!(
            page_urls(&state, &private[0].id),
            ["https://example.com/from-popup"]
        );
    }

    #[test]
    fn a_private_link_from_a_retired_tab_does_not_use_the_front_profile() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let live = Live::new("engine-private-link-retired");
        let tab = live.app.engine_tab(&live.tab).unwrap();
        live.engine.emit(engine::EngineEvent::Service(engine::ServiceEvent {
            topic: ENGINE_LINK_TOPIC.into(),
            profile: None,
            off_the_record: false,
            payload: json!({
                "tab": tab.get(),
                "data": { "url": "https://example.com/gone", "disposition": "incognito", "userGesture": true }
            }),
        }));
        live.app.unbind_tab(&live.tab);
        live.pump();
        assert!(private_windows(&live.app.store().snapshot()).is_empty());
    }

    #[test]
    fn a_private_link_skips_a_window_pending_close() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let live = Live::new("engine-private-link-closing");
        live.engine_asks("incognito", "https://example.com/old");
        let closing = private_windows(&live.app.store().snapshot())[0].id.clone();
        live.app
            .engine_window_closing(live.app.engine_window(&closing).unwrap());
        live.engine_asks("incognito", "https://example.com/new");
        let state = live.app.store().snapshot();
        assert_eq!(private_windows(&state).len(), 2);
        assert_eq!(page_urls(&state, &closing), ["https://example.com/old"]);
        assert_eq!(
            page_urls(&state, &state.focus_order[0]),
            ["https://example.com/new"]
        );
    }

    #[test]
    fn a_background_link_asked_for_before_its_window_switched_profile_opens_nothing() {
        let live = Live::new("engine-moved-profile");
        let work = live
            .open(Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .profile
            .expect("a profile");
        live.open(Action::SwitchProfile {
            window: live.window.clone(),
            profile: work,
        });
        live.engine_asks("background", "https://example.com/late");
        let state = live.app.store().snapshot();
        assert!(
            !has_url(&state, "https://example.com/late"),
            "a link from the old profile never opens in the new one"
        );
    }

    #[test]
    fn a_split_link_asked_for_by_a_tab_no_longer_in_front_splits_nothing() {
        let live = Live::new("engine-moved-tab");
        let other = live
            .open(Action::NewTab {
                window: live.window.clone(),
                tab: state::actions::NewTab {
                    url: Some("https://other.example/".into()),
                    ..state::actions::NewTab::default()
                },
            })
            .tab
            .expect("another tab");
        assert_eq!(
            live.app
                .store()
                .snapshot()
                .active_tab(live.window.as_str())
                .map(|t| t.id.clone()),
            Some(other.clone())
        );
        live.engine_asks("split", "https://example.com/late-split");
        let state = live.app.store().snapshot();
        assert!(state.split_of(other.as_str()).is_none());
        assert!(state.split_of(live.tab.as_str()).is_none());
        assert!(!has_url(&state, "https://example.com/late-split"));
    }

    #[test]
    fn a_split_click_that_finds_no_room_opens_the_link_in_its_own_tab() {
        let live = Live::new("engine-full-split");
        for pane in 1..state::splits::MAX_SPLIT_PANES {
            live.open(Action::OpenSplitPane {
                window: live.window.clone(),
                side: SplitSide::Right,
                url: Some(format!("https://example.com/pane-{pane}")),
            });
        }
        let link = "https://example.com/one-too-many";
        live.app
            .open_link(live.tab.clone(), LinkAction::Split, link.into(), None);
        live.pump();
        let state = live.app.store().snapshot();
        let split = state.split_of(live.tab.as_str()).expect("the full split");
        assert_eq!(split.tab_ids().len(), state::splits::MAX_SPLIT_PANES);
        assert_eq!(
            state.tab(live.tab.as_str()).map(|tab| tab.url.as_str()),
            Some(link)
        );
    }

    #[test]
    fn a_split_click_inside_an_open_peek_splits_beside_the_page_under_it() {
        let live = Live::new("engine-peek-split");
        live.engine_asks("peek", "https://example.com/peeked");
        let peek = live
            .app
            .store()
            .snapshot()
            .window(live.window.as_str())
            .and_then(|w| w.chrome.peek.clone())
            .expect("a peek is open");
        live.engine_asks_from(&peek.tab_id, "split", "https://example.com/beside-peek");
        let state = live.app.store().snapshot();
        let split = state
            .split_of(live.tab.as_str())
            .expect("the split opened beside the page under the peek");
        assert!(
            split.tab_ids().iter().any(|pane| state
                .tab(pane.as_str())
                .is_some_and(|t| t.url == "https://example.com/beside-peek")),
            "the split shows the clicked link"
        );
    }

    #[test]
    fn a_split_click_from_a_peek_hidden_behind_another_tab_splits_nothing() {
        let live = Live::new("engine-hidden-peek");
        live.engine_asks("peek", "https://example.com/peeked");
        let peek = live
            .app
            .store()
            .snapshot()
            .window(live.window.as_str())
            .and_then(|w| w.chrome.peek.clone())
            .expect("a peek is open");
        let other = live
            .open(Action::NewTab {
                window: live.window.clone(),
                tab: state::actions::NewTab {
                    url: Some("https://other.example/".into()),
                    ..state::actions::NewTab::default()
                },
            })
            .tab
            .expect("another tab");
        let state = live.app.store().snapshot();
        assert!(
            state.shown_peek(live.window.as_str()).is_none(),
            "the peek is hidden behind the other tab"
        );
        live.engine_asks_from(&peek.tab_id, "split", "https://example.com/hidden-split");
        let state = live.app.store().snapshot();
        assert!(state.split_of(other.as_str()).is_none());
        assert!(state.split_of(live.tab.as_str()).is_none());
        assert!(!has_url(&state, "https://example.com/hidden-split"));
    }

    #[test]
    fn the_engine_hears_the_saved_link_keys_before_any_saved_page_opens() {
        use engine::MockBrowserEngine;
        use engine::mock::MockCall;

        let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("engine-keys-first"),
        ));
        store
            .dispatch(Action::UpdateSettings {
                patch: state::settings::SettingsPatch::new().set("peekModifier", "alt"),
                from_sync: false,
            })
            .expect("settings");
        let saved = store
            .dispatch(Action::OpenWindow {
                kind: WindowKind::Main,
                profile: None,
                url: Some("https://saved.example/".into()),
                frame: None,
            })
            .expect("a window")
            .tab
            .expect("its page");
        let engine = std::sync::Arc::new(MockBrowserEngine::started());
        let shared: std::sync::Arc<dyn BrowserEngine> = engine.clone();
        let app = AppCoordinator::new(store, shared, crate::CoordinatorConfig::default());
        app.set_waker(|| {});
        app.start();
        for _ in 0..12 {
            app.poll_parked();
            if app.pump().rounds == 0 && app.poll_parked() == 0 {
                break;
            }
        }
        assert!(app.engine_tab(&saved).is_some(), "the saved page opened");
        let first = engine.calls().into_iter().find_map(|call| match call {
            MockCall::LinkKeys {
                peek,
                split,
                tabs_open,
            } => Some((peek, split, tabs_open)),
            _ => None,
        });
        assert_eq!(
            first,
            Some(("alt".to_owned(), "altShift".to_owned(), 0)),
            "the saved keys reach the engine before its first page"
        );
    }

    #[test]
    fn the_engine_learns_the_peek_and_split_keys_once_per_change() {
        let live = Live::new("engine-keys");
        assert_eq!(
            live.app.bridge.lock().link_keys_applied,
            Some(("shift", "altShift"))
        );
        live.app
            .dispatch_action(Action::UpdateSettings {
                patch: state::settings::SettingsPatch::new().set("peekModifier", "alt"),
                from_sync: false,
            })
            .expect("settings");
        live.pump();
        assert_eq!(
            live.app.bridge.lock().link_keys_applied,
            Some(("alt", "altShift"))
        );
    }

    #[test]
    fn the_engine_learns_which_pages_peek_other_sites_as_tabs_are_pinned_and_the_setting_changes() {
        use engine::mock::MockCall;

        let live = Live::new("engine-other-sites");
        let page = live.app.engine_tab(&live.tab).expect("the tab is live");
        let sent = || -> Vec<Vec<EngineTabId>> {
            live.engine
                .calls()
                .into_iter()
                .filter_map(|call| match call {
                    MockCall::PagesPeekingOtherSites(pages) => Some(pages),
                    _ => None,
                })
                .collect()
        };
        assert!(sent().is_empty(), "an unpinned tab's links open as usual");
        let set_pin = |pin| {
            live.open(Action::SetPin {
                tab: live.tab.clone(),
                pin,
            });
        };
        let set_peek = |on: bool| {
            live.open(Action::UpdateSettings {
                patch: state::settings::SettingsPatch::new().set("peekLinksToOtherSites", on),
                from_sync: false,
            });
        };
        set_pin(Some(state::model::TabPin::Row));
        assert_eq!(sent(), vec![vec![page]]);
        live.pump();
        set_peek(false);
        assert_eq!(sent(), vec![vec![page], vec![]]);
        set_peek(true);
        set_pin(None);
        assert_eq!(sent(), vec![vec![page], vec![], vec![page], vec![]]);
    }

    #[test]
    fn the_click_point_comes_from_the_main_frame_only() {
        let data = json!({ "x": 120.0, "y": 48.5 });
        assert_eq!(click_px(&data, true), Some([120.0, 48.5]));
        assert_eq!(click_px(&data, false), None);
        assert_eq!(click_px(&json!({ "x": -1.0, "y": 2.0 }), true), None);
        assert_eq!(click_px(&json!({ "x": "a" }), true), None);
    }

    #[test]
    fn keys_map_to_peek_and_split() {
        assert_eq!(
            link_action("shift", "shift", "altShift"),
            Some(LinkAction::Peek)
        );
        assert_eq!(
            link_action("altShift", "shift", "altShift"),
            Some(LinkAction::Split)
        );
        assert_eq!(link_action("alt", "shift", "altShift"), None);
        assert_eq!(link_action("", "shift", "altShift"), None);
    }

    #[test]
    fn a_peek_needs_a_fresh_real_mouse_up_with_its_key() {
        let now = Instant::now();
        let mut mouse = MouseUp {
            at: Some(now),
            keys: KEY_SHIFT,
            seq: 1,
            used: 0,
            pressed_since: false,
        };
        assert_eq!(refusal(&mouse, KEY_SHIFT, now), None);
        assert!(refusal(&mouse, KEY_OPTION, now).is_some());
        assert!(refusal(&mouse, KEY_SHIFT, now + Duration::from_secs(11)).is_some());
        mouse.used = 1;
        assert!(refusal(&mouse, KEY_SHIFT, now).is_some());
        mouse.used = 0;
        mouse.pressed_since = true;
        assert!(refusal(&mouse, KEY_SHIFT, now).is_some());
        assert!(refusal(&MouseUp::default(), KEY_SHIFT, now).is_some());
    }
}
