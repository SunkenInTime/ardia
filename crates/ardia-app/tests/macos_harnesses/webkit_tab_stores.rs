pub(crate) fn run() {
    std::process::exit(macos::run());
}

mod macos {
    use std::sync::Arc;
    use std::time::Duration;

    use ardia_app::scripting::{self, ScriptReply, ScriptRequest};
    use ardia_app::webkit::{
        WebKitEvent, WebKitNavigation, WebKitSink, page, services::PageMessage,
    };
    use ardia_app::{AppCoordinator, CoordinatorConfig};
    use ardia_engine::{BrowserEngine, EngineBackend, EngineEvent, MockBrowserEngine};
    use ardia_state::actions::{Action, NewTab};
    use ardia_state::ids::IdGen;
    use ardia_state::model::{PageEngine, PageKind};
    use ardia_state::persistence::session::{LoadOptions, SessionData};
    use ardia_state::settings::SettingsPatch;
    use ardia_state::windows::WindowKind;
    use ardia_state::{BrowserState, BrowserStore, ProfileId, TabId, WindowId};
    use ardia_ui::UiHost;
    use ardia_ui::host::HostCommand;
    use objc2::rc::autoreleasepool;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};

    use crate::common::native::{Run, pump as run_loop};

    const SITE: &str = "http://127.0.0.1:9/";
    const PINNED: &str = "http://127.0.0.1:9/home";
    const CHROMIUM: &str = "http://localhost:9/";
    const LIVE_PAGE: &str = "<title>Live</title><script>const load = Number(sessionStorage.load || 0) + 1; sessionStorage.load = load; document.documentElement.dataset.load = load;</script>";
    const LIVE_RETITLES: u32 = 8;
    const CLICKED_PAGE: &str = "<title>none</title><script>document.title = `opened by ${opener ? opener.document.title : \"nobody\"} as ${name}`;</script>";
    const GREETING_PAGE: &str = "<title>Waiting</title><script>const greet = (name) => { document.title = `Hello ${name}`; };</script>";
    const SHOP_PAGE: &str = "<title>Shop</title><link rel=\"icon\" href=\"/shop.png\"><script>addEventListener(\"pageshow\", (event) => { if (event.persisted) { document.title = \"Shop again\"; history.pushState({}, \"\", \"/shop/item\"); } });</script>";

    struct Harness {
        app: Arc<AppCoordinator>,
        engine: Arc<MockBrowserEngine>,
        _dir: tempfile::TempDir,
    }

    impl Harness {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("data dir");
            let store = Arc::new(BrowserStore::in_memory(
                BrowserState::from_session(
                    SessionData::fresh(LoadOptions::default()),
                    1_795_000_000_000,
                ),
                IdGen::with_launch("stores"),
            ));
            let engine = Arc::new(MockBrowserEngine::started().reporting(EngineBackend::Mac));
            let shared: Arc<dyn BrowserEngine> = engine.clone();
            let app = AppCoordinator::new(
                store,
                shared,
                CoordinatorConfig {
                    scratch: true,
                    data_dir: Some(dir.path().to_path_buf()),
                    ..CoordinatorConfig::default()
                },
            );
            app.set_waker(|| {});
            app.start();
            app.install_webkit_services();
            let h = Harness {
                app,
                engine,
                _dir: dir,
            };
            h.act(Action::UpdateSettings {
                patch: SettingsPatch::new()
                    .set("warnBeforeMovingTabsToProfile", false)
                    .set("engineSwitchCarriesSiteData", false),
                from_sync: false,
            });
            h.app.set_website_engine(SITE, Some(PageEngine::Webkit));
            h.pump();
            h
        }

        fn pump(&self) {
            for _ in 0..12 {
                self.app.poll_parked();
                if self.app.pump().rounds == 0 && self.app.poll_parked() == 0 {
                    break;
                }
            }
            run_loop(Duration::from_millis(20));
        }

        fn act(&self, action: Action) -> ardia_state::Outcome {
            let outcome = self.app.dispatch_action(action).expect("action");
            self.pump();
            outcome
        }

        fn state(&self) -> Arc<BrowserState> {
            self.app.store().snapshot()
        }

        fn window(&self) -> WindowId {
            let state = self.state();
            state
                .window_order
                .iter()
                .find(|id| {
                    state
                        .window(id.as_str())
                        .is_some_and(|w| w.kind == WindowKind::Main)
                })
                .cloned()
                .expect("a main window")
        }

        fn new_tab(&self, url: &str) -> TabId {
            self.act(Action::NewTab {
                window: self.window(),
                tab: NewTab {
                    url: Some(url.into()),
                    ..NewTab::default()
                },
            })
            .tab
            .expect("tab")
        }

        fn sleep_background_tab(&self, tab: &TabId) {
            if let Some(engine_tab) = self.app.engine_tab(tab) {
                assert!(
                    self.engine
                        .discard(engine_tab)
                        .expect("discard Chromium page")
                );
                self.pump();
            } else {
                self.act(Action::SleepTabs {
                    tabs: vec![tab.clone()],
                });
            }
        }

        fn profile(&self, name: &str) -> ProfileId {
            self.act(Action::CreateProfile {
                name: name.into(),
                color: None,
                icon: None,
            })
            .profile
            .expect("profile")
        }
    }

    fn store_of(tab: &TabId) -> Option<usize> {
        let web = page::web_of(tab)?;
        let store = unsafe { web.configuration().websiteDataStore() };
        Some(objc2::rc::Retained::as_ptr(&store) as usize)
    }

    fn store_for(state: &BrowserState, profile: &ProfileId) -> Option<usize> {
        let store = page::store_for(&state.engine_profile(profile), profile.is_incognito())?;
        Some(objc2::rc::Retained::as_ptr(&store) as usize)
    }

    fn sink_of(tab: &TabId) -> Option<WebKitSink> {
        let web = page::web_of(tab)?;
        page::owner_of(&web).map(|(_, sink)| sink)
    }

    fn closed(web: &objc2_web_kit::WKWebView) -> bool {
        unsafe { msg_send![web, _isClosed] }
    }

    fn a_moved_tab_reopens_in_the_new_profiles_store(run: &mut Run) {
        let h = Harness::new();
        let tab = h.new_tab(SITE);
        let home = h.state().tab(tab.as_str()).expect("tab").profile_id.clone();
        run.check(
            "a WebKit tab opens in its own profile's store",
            page::has(&tab) && store_of(&tab) == store_for(&h.state(), &home),
        );
        let work = h.profile("Work");
        h.act(Action::MoveTabsToProfile {
            tabs: vec![tab.clone()],
            profile: work.clone(),
            before: None,
            background: false,
        });
        h.pump();
        let state = h.state();
        run.check(
            "the tab now belongs to Work",
            state.tab(tab.as_str()).map(|t| &t.profile_id) == Some(&work),
        );
        run.check(
            "a WebKit tab moved to another profile reopens in that profile's store",
            page::has(&tab)
                && store_of(&tab) == store_for(&state, &work)
                && store_of(&tab) != store_for(&state, &home),
        );
        page::close(&tab);
    }

    fn an_unloaded_pinned_tab_closes_its_page_and_reopens_at_its_pinned_url(run: &mut Run) {
        let h = Harness::new();
        let tab = h.new_tab(PINNED);
        h.act(Action::PinTabs {
            tabs: vec![tab.clone()],
            pin: Some(ardia_state::model::TabPin::TILE),
        });
        h.act(Action::UpdatePage {
            tab: tab.clone(),
            update: ardia_state::actions::PageUpdate {
                url: Some(format!("{SITE}elsewhere")),
                ..Default::default()
            },
        });
        let other = h.new_tab(SITE);
        h.pump();
        run.check(
            "the pinned tab still has its page out of sight before it's unloaded",
            page::has(&tab),
        );
        let old_sink = sink_of(&tab).expect("the original WebKit sink");
        let old_web = page::web_of(&tab);
        let before = old_web
            .as_ref()
            .map(|web| objc2::rc::Retained::as_ptr(web) as usize);
        h.act(Action::CloseTabs {
            tabs: vec![tab.clone()],
            last_closes_window: false,
        });
        h.pump();
        let state = h.state();
        let listed = state.tab(tab.as_str()).expect("tab");
        run.check(
            "an unloaded WebKit tab out of sight is asleep",
            listed.page.kind == PageKind::Asleep,
        );
        run.check(
            "an unloaded WebKit tab out of sight lets go of its WKWebView",
            !page::has(&tab),
        );
        run.check(
            "a page closed for sleep ends even while something else still holds its view",
            old_web.as_deref().is_some_and(closed),
        );
        drop(old_web);
        h.act(Action::ActivateTab { tab: tab.clone() });
        h.pump();
        let url = page::web_of(&tab).and_then(|web| unsafe {
            web.URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
        });
        let reopened_at = h
            .state()
            .tab(tab.as_str())
            .map(|t| t.live.navigation.clone().unwrap_or_else(|| t.url.clone()));
        let after = page::web_of(&tab).map(|web| objc2::rc::Retained::as_ptr(&web) as usize);
        run.check(
            "an unloaded pinned WebKit tab reopens in a new page at its pinned address",
            page::has(&tab)
                && after.is_some()
                && after != before
                && reopened_at.as_deref() == Some(PINNED)
                && url.as_deref().is_none_or(|url| url == PINNED),
        );
        let current_sink = sink_of(&tab).expect("the reopened WebKit sink");
        current_sink(
            tab.clone(),
            WebKitEvent::Committed {
                url: PINNED.to_owned(),
                finished_pending: false,
            },
        );
        current_sink(tab.clone(), WebKitEvent::Media { audible: false });
        old_sink(tab.clone(), WebKitEvent::Media { audible: true });
        h.app.pump();
        run.check(
            "retired WebKit media does not mark the reopened pin audible",
            h.state()
                .tab(tab.as_str())
                .is_some_and(|tab| !tab.live.discarded && !tab.live.audible),
        );
        current_sink(tab.clone(), WebKitEvent::Media { audible: true });
        h.app.pump();
        run.check(
            "the reopened WebKit page can report audible media",
            h.state()
                .tab(tab.as_str())
                .is_some_and(|tab| tab.live.audible),
        );
        page::close(&tab);
        page::close(&other);
    }

    fn media_source(run: &mut Run, h: &Harness, engine: PageEngine) -> (TabId, String) {
        h.app
            .set_website_engine(CHROMIUM, Some(PageEngine::Chromium));
        if engine == PageEngine::Chromium {
            return (h.new_tab(CHROMIUM), CHROMIUM.into());
        }
        let base = serve();
        h.app.set_website_engine(&base, Some(PageEngine::Webkit));
        let before = format!("{base}/before");
        let source = format!("{base}/media");
        let (tab, _) = opened_after_visiting(run, h, &[&before, &source]);
        (tab, source)
    }

    fn scripted_navigation_recovers_background_webkit_media(
        run: &mut Run,
        engine: PageEngine,
        reload: bool,
    ) {
        let h = Harness::new();
        let (tab, source) = media_source(run, &h, engine);
        let old_sink = sink_of(&tab);
        let before = page::generation(&tab);
        let front = h.new_tab(&format!("{SITE}front"));
        h.sleep_background_tab(&tab);
        run.check(
            "sleep discards the page before scripted navigation to WebKit",
            !page::has(&tab)
                && h.state()
                    .tab(tab.as_str())
                    .is_some_and(|t| t.page.is_asleep() && t.live.discarded),
        );

        let target = if reload {
            source.clone()
        } else {
            format!("{SITE}resumed")
        };
        let request = if reload {
            ScriptRequest::Reload {
                tab: tab.to_string(),
            }
        } else {
            ScriptRequest::SetUrl {
                tab: tab.to_string(),
                url: target.clone(),
            }
        };
        assert_eq!(
            futures::executor::block_on(scripting::run(&h.app, request)),
            Ok(ScriptReply::Done)
        );
        h.app.pump();
        run.check(
            "scripted navigation reopens WebKit without selecting its tab",
            page::generation(&tab).is_some_and(|generation| Some(generation) != before)
                && h.state()
                    .active_tab(h.window().as_str())
                    .is_some_and(|t| t.id == front),
        );
        let new_sink = sink_of(&tab).expect("the fresh WebKit sink");
        if let Some(old_sink) = old_sink {
            old_sink(
                tab.clone(),
                WebKitEvent::Committed {
                    url: source,
                    finished_pending: false,
                },
            );
            h.app.pump();
            run.check(
                "a commit from the retired WebKit page leaves the discard state alone",
                h.state()
                    .tab(tab.as_str())
                    .is_some_and(|t| t.live.discarded),
            );
        }

        new_sink(
            tab.clone(),
            WebKitEvent::Committed {
                url: target,
                finished_pending: false,
            },
        );
        new_sink(tab.clone(), WebKitEvent::Media { audible: true });
        new_sink(
            tab.clone(),
            WebKitEvent::Message(PageMessage {
                kind: "nowPlaying".into(),
                data: serde_json::json!({ "title": "Resumed", "playbackState": "playing", "controllable": true }),
                frame: "main".into(),
                main_frame: true,
                origin: None,
                autofill: false,
                page_url: None,
            }),
        );
        h.app.pump();
        run.check(
            "the fresh WebKit commit restores background audibility",
            h.state()
                .tab(tab.as_str())
                .is_some_and(|t| !t.live.discarded && t.live.audible),
        );
        run.check(
            "the fresh background page can show the sidebar media card",
            h.app
                .media_session(&tab)
                .is_some_and(|session| session.now.title == "Resumed")
                && h.state()
                    .active_tab(h.window().as_str())
                    .is_some_and(|t| t.id == front),
        );
        page::close(&tab);
        page::close(&front);
    }

    fn scripted_navigation_recovers_background_chromium_media(
        run: &mut Run,
        engine: PageEngine,
        reload: bool,
    ) {
        let h = Harness::new();
        let (tab, source) = media_source(run, &h, engine);
        let front = h.new_tab(&format!("{SITE}front"));
        let original_engine_tab = h.app.engine_tab(&tab);
        h.sleep_background_tab(&tab);
        run.check(
            "sleep discards the page before scripted navigation to Chromium",
            !page::has(&tab)
                && h.state()
                    .tab(tab.as_str())
                    .is_some_and(|t| t.page.is_asleep() && t.live.discarded),
        );

        let chromium = if reload {
            source
        } else {
            format!("{CHROMIUM}resumed")
        };
        let request = if reload {
            ScriptRequest::Reload {
                tab: tab.to_string(),
            }
        } else {
            ScriptRequest::SetUrl {
                tab: tab.to_string(),
                url: chromium.clone(),
            }
        };
        assert_eq!(
            futures::executor::block_on(scripting::run(&h.app, request)),
            Ok(ScriptReply::Done)
        );
        h.pump();
        let live = h.app.engine_tab(&tab).expect("a fresh Chromium binding");
        let info = h.engine.tab_info(live).expect("the bound page");
        run.check(
            "scripted navigation binds a live Chromium page without selecting it",
            original_engine_tab.is_none_or(|old| old == live)
                && !info.discarded
                && !info.closed
                && info.url == chromium
                && !page::has(&tab)
                && h.state()
                    .active_tab(h.window().as_str())
                    .is_some_and(|t| t.id == front),
        );

        h.engine.emit(EngineEvent::AudioChanged {
            tab: live,
            audible: true,
            muted: false,
        });
        h.engine.emit(EngineEvent::PageMessage {
            tab: live,
            message: ardia_engine::PageMessage {
                kind: "nowPlaying".into(),
                json: r#"{"title":"Chromium media","playbackState":"playing","controllable":true}"#
                    .into(),
                frame_id: "main".into(),
                main_frame: true,
                origin: None,
            },
        });
        h.pump();
        run.check(
            "Chromium resumes background audibility after navigation",
            h.state()
                .tab(tab.as_str())
                .is_some_and(|t| !t.live.discarded && t.live.audible),
        );
        run.check(
            "the new Chromium page reports Now Playing before selection",
            h.app
                .media_session(&tab)
                .is_some_and(|session| session.now.title == "Chromium media")
                && h.state()
                    .active_tab(h.window().as_str())
                    .is_some_and(|t| t.id == front),
        );
        h.act(Action::CloseTabs {
            tabs: vec![tab],
            last_closes_window: false,
        });
        page::close(&front);
    }

    fn an_event_from_the_page_before_a_move_is_not_applied_after_it(run: &mut Run) {
        let h = Harness::new();
        let tab = h.new_tab(SITE);
        let old_sink = sink_of(&tab).expect("the first page's sink");
        let work = h.profile("Work");
        h.act(Action::MoveTabsToProfile {
            tabs: vec![tab.clone()],
            profile: work.clone(),
            before: None,
            background: false,
        });
        h.pump();
        run.check(
            "the moved tab has a page in Work's store",
            page::has(&tab) && store_of(&tab) == store_for(&h.state(), &work),
        );
        let stale = format!("{SITE}stale");
        old_sink(
            tab.clone(),
            WebKitEvent::Navigation(WebKitNavigation {
                url: stale.clone(),
                committed_url: stale.clone(),
                title: "Stale".into(),
                ..WebKitNavigation::default()
            }),
        );
        old_sink(tab.clone(), WebKitEvent::Zoom(1.5));
        h.pump();
        let listed = h.state().tab(tab.as_str()).cloned().expect("tab");
        run.check(
            "a navigation the old page queued before the move doesn't reach the reopened tab",
            listed.url != stale && listed.title != "Stale",
        );
        run.check(
            "a zoom the old page queued before the move doesn't reach the reopened tab",
            (listed.zoom - 1.0).abs() < 1e-6,
        );
        let new_sink = sink_of(&tab).expect("the new page's sink");
        new_sink(tab.clone(), WebKitEvent::Zoom(1.25));
        h.pump();
        run.check(
            "the reopened page's own events still apply",
            h.state()
                .tab(tab.as_str())
                .is_some_and(|t| (t.zoom - 1.25).abs() < 1e-6),
        );
        page::close(&tab);
    }

    fn serve() -> String {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("its address").port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut stream = stream;
                    let mut reader = BufReader::new(stream.try_clone().expect("a reader"));
                    let mut line = String::new();
                    let _ = reader.read_line(&mut line);
                    loop {
                        let mut header = String::new();
                        if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                            break;
                        }
                    }
                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let body = match path.as_str() {
                        "/opener" => {
                            "<title>opener</title><script>window.open(\"/popup\");</script>"
                        }
                        "/clicked" => CLICKED_PAGE,
                        "/live" => LIVE_PAGE,
                        "/greets" => GREETING_PAGE,
                        "/shop" => SHOP_PAGE,
                        _ => "<title>page</title>",
                    };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body.as_bytes());
                });
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    fn until(h: &Harness, seconds: u64, done: impl Fn() -> bool) -> bool {
        let give_up = std::time::Instant::now() + Duration::from_secs(seconds);
        while std::time::Instant::now() < give_up {
            run_loop(Duration::from_millis(50));
            if done() {
                return true;
            }
            h.pump();
        }
        done()
    }

    fn title_of(tab: &TabId) -> Option<String> {
        page::web_of(tab).and_then(|web| unsafe { web.title() }.map(|title| title.to_string()))
    }

    fn retitle_live_page(h: &Harness, tab: &TabId, load: u32) -> bool {
        if !until(h, 15, || title_of(tab).as_deref() == Some("Live")) {
            return false;
        }
        (1..=LIVE_RETITLES).all(|n| {
            let icon = if n == LIVE_RETITLES {
                "const icon = document.createElement(\"link\"); icon.rel = \"icon\"; icon.href = \"/live.png\"; document.head.appendChild(icon);"
            } else {
                ""
            };
            page::evaluate(
                tab,
                &format!(
                    "document.title = `({n}) Live ${{document.documentElement.dataset.load}}`; {icon} post(\"result\", \"1\")"
                ),
                Box::new(|_| {}),
            );
            let wanted = format!("({n}) Live {load}");
            until(h, 15, || title_of(tab).as_deref() == Some(wanted.as_str()))
        })
    }

    fn a_closing_page_answers_its_waiting_popup_decision(run: &mut Run) {
        let h = Harness::new();
        let base = serve();
        h.app
            .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
        let tab = h.new_tab(&format!("{base}/opener"));
        let waiting = until(&h, 15, || page::popup_decisions_waiting() > 0);
        run.check(
            "a blocked window.open waits for the site's pop-up answer",
            waiting,
        );
        page::close(&tab);
        run.check(
            "closing the page answers its waiting pop-up decision instead of leaving it parked",
            page::popup_decisions_waiting() == 0,
        );
    }

    fn a_clicked_link_moves_its_page_and_leaves_the_next_click_alone(run: &mut Run) {
        use ardia_app::peek_links::{last_mouse_up, note_mouse_down, note_mouse_up};
        let now = std::time::Instant::now;
        for opens_in in ["littleArdia", "peek", "tab"] {
            let h = Harness::new();
            let base = serve();
            let link = format!("{base}/clicked");
            h.app
                .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
            h.act(Action::UpdateSettings {
                patch: SettingsPatch::new()
                    .set("newTabLinksOpenIn", opens_in)
                    .set("switchToExistingTab", "sameWindow"),
                from_sync: false,
            });
            let shown = (opens_in == "tab").then(|| h.new_tab(&link));
            let tab = h.new_tab(&format!("{base}/greets"));
            let ready = until(&h, 15, || title_of(&tab).as_deref() == Some("Waiting"));
            let before = h.state();
            note_mouse_down();
            note_mouse_up(0, now());
            page::run_bookmarklet(&tab, "javascript:window.open('/clicked', 'kept')");
            let give_up = now() + Duration::from_secs(5);
            while page::held_count() == 0 && now() < give_up {
                run_loop(Duration::from_millis(5));
            }
            let held = page::held_count() == 1;
            note_mouse_down();
            note_mouse_up(0, now());
            let second = last_mouse_up();
            let opened = held && until(&h, 5, || page::held_count() == 0);
            run.check(
                &format!("{opens_in}: a click made while a link opens isn't used up by it"),
                ready && opened && last_mouse_up() == second,
            );
            let state = h.state();
            let mut made = state.tabs.values();
            let made = made.find(|t| !before.tabs.contains_key(t.id.as_str()));
            if let Some(shown) = &shown {
                let front = state.active_tab(h.window().as_str());
                run.check(
                    "tab: the link switches to the tab that already shows it",
                    opened && made.is_none() && front.is_some_and(|t| t.id == *shown),
                );
            } else {
                let titled = |t: &ardia_state::tabs::Tab| {
                    let title = "opened by Waiting as kept";
                    until(&h, 10, || title_of(&t.id).as_deref() == Some(title))
                };
                let kind = |t: &ardia_state::tabs::Tab| {
                    state.window(t.window_id.as_str()).map(|window| window.kind)
                };
                let little = opens_in == "littleArdia";
                run.check(
                    &format!("{opens_in}: the page the link opened arrives, not a fresh one"),
                    made.is_some_and(|t| {
                        t.url == link
                            && t.profile_id == before.tabs[&tab].profile_id
                            && t.live.peek != little
                            && (kind(t) == Some(WindowKind::LittleArdia)) == little
                            && titled(t)
                    }),
                );
            }
            for id in made.map(|t| &t.id).into_iter().chain(&shown).chain([&tab]) {
                page::close(id);
            }
        }
    }

    fn a_bookmarklet_runs_in_a_webkit_pages_own_world(run: &mut Run) {
        let h = Harness::new();
        let base = serve();
        h.app
            .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
        let tab = h.new_tab(&format!("{base}/greets"));
        let titled = |title: &str| until(&h, 5, || title_of(&tab).as_deref() == Some(title));
        let open = |bookmarklet: &str| {
            h.app.send(ardia_ui::host::HostCommand::RunBookmarklet(
                tab.clone(),
                bookmarklet.to_owned(),
            ));
            h.pump();
        };
        run.check(
            "the greeting page opens in WebKit",
            titled("Waiting") && page::has(&tab),
        );
        open("javascript:greet(%22there%22)");
        run.check(
            "a bookmarklet calls the WebKit page's own function",
            titled("Hello there"),
        );
        let counting =
            "javascript:const n = (window.runs || 0) + 1; window.runs = n; greet(n) // counts";
        open(counting);
        let first = titled("Hello 1");
        open(counting);
        run.check(
            "a bookmarklet with its own const and a comment at its end runs again on the same page",
            first && titled("Hello 2"),
        );
        open("javascript:missing.call()");
        open("javascript:greet(%22again%22)");
        run.check(
            "a bookmarklet that fails doesn't keep the next one from running",
            titled("Hello again"),
        );
        page::close(&tab);
    }

    fn a_private_tab_closed_right_after_loading_writes_no_tab_history(run: &mut Run) {
        let h = Harness::new();
        let history = tempfile::tempdir().expect("a history folder");
        page::set_history_dir(Some(history.path().to_path_buf()));
        let base = serve();
        h.app
            .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
        let window = h
            .act(Action::OpenWindow {
                kind: WindowKind::Incognito,
                profile: None,
                url: Some(format!("{base}/private")),
                frame: None,
            })
            .window
            .expect("a private window");
        h.pump();
        let tab = h
            .state()
            .window(window.as_str())
            .and_then(|w| w.active_tab().cloned())
            .expect("its tab");
        let loaded = until(&h, 15, || title_of(&tab).as_deref() == Some("page"));
        run.check("the private tab loads in WebKit", loaded);
        let still_held = page::web_of(&tab);
        page::close(&tab);
        let unscheduled = until(&h, 10, || !page::history_save_scheduled(&tab));
        let drained =
            page::history_saved_by(std::time::Instant::now() + Duration::from_secs(5)).finished;
        run.check(
            "the closed private tab leaves no history save waiting",
            unscheduled && drained,
        );
        drop(still_held);
        let mut written = Vec::new();
        let mut stack = vec![history.path().to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                if entry.path().is_dir() {
                    stack.push(entry.path());
                } else {
                    written.push(entry.path());
                }
            }
        }
        page::set_history_dir(None);
        run.check(
            "a private tab's history is never written to disk, even after its page closed",
            written.is_empty(),
        );
    }

    fn a_webkit_page_that_retitles_itself_keeps_one_history_visit_per_load(run: &mut Run) {
        let h = Harness::new();
        let base = serve();
        h.app
            .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
        let url = format!("{base}/live");
        let tab = h.new_tab(&url);
        let state = h.state();
        let profile = state.engine_profile(&state.tab(tab.as_str()).expect("tab").profile_id);
        let row = || {
            h.state().history.get(&profile).and_then(|history| {
                history.get(&url).map(|entry| {
                    let row = entry.row();
                    (
                        row.visits,
                        row.title.to_owned(),
                        row.favicon.map(str::to_owned),
                    )
                })
            })
        };
        let visits = || row().map(|(visits, _, _)| visits);
        let retitled = retitle_live_page(&h, &tab, 1);
        h.pump();
        run.check(
            "a WebKit page that retitles itself eight times keeps one History visit",
            retitled && visits() == Some(1),
        );
        let icon = format!("{base}/live.png");
        let refined = until(&h, 15, || {
            row() == Some((1, "(8) Live 1".into(), Some(icon.clone())))
        });
        run.check(
            "the WebKit visit takes the page's last title and its own icon without a new visit",
            refined,
        );
        page::reload(&tab, false);
        let reloaded = retitle_live_page(&h, &tab, 2);
        h.pump();
        run.check(
            "reloading the WebKit page adds exactly one more History visit",
            reloaded && visits() == Some(2),
        );
        page::close(&tab);
    }

    fn the_control_socket_steers_a_webkit_page_as_the_toolbar_does(run: &mut Run) {
        let h = Harness::new();
        let base = serve();
        h.app
            .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
        let tab = h.new_tab(&format!("{base}/live"));
        let titled = |title: &str| until(&h, 15, || title_of(&tab).as_deref() == Some(title));
        let ask = |method: &str, mut params: serde_json::Value| {
            params["tab"] = serde_json::json!(tab.as_str());
            let answer = h.app.answer_control(method, &params);
            if let Err(problem) = &answer {
                eprintln!("     {method}: {problem:?}");
            }
            h.pump();
            answer.is_ok()
        };
        let loads_again = |start: &dyn Fn() -> bool| {
            let before = page::document_count(&tab);
            start() && until(&h, 15, || page::document_count(&tab) > before)
        };
        run.check("a page opens in WebKit", titled("Live") && page::has(&tab));
        run.check(
            "the toolbar's reload loads the WebKit page again",
            loads_again(&|| {
                h.app.send(HostCommand::Reload(tab.clone(), false));
                true
            }),
        );
        run.check(
            "tabs.reload loads the WebKit page again",
            loads_again(&|| ask("tabs.reload", serde_json::json!({}))),
        );
        run.check(
            "tabs.reload with bypassCache loads the WebKit page again",
            loads_again(&|| ask("tabs.reload", serde_json::json!({ "bypassCache": true }))),
        );
        let second = format!("{base}/second");
        let went = ask("tabs.navigate", serde_json::json!({ "url": second }));
        let can = |back: bool| {
            until(&h, 15, || {
                h.state().tab(tab.as_str()).is_some_and(|tab| {
                    if back {
                        tab.live.can_go_back
                    } else {
                        tab.live.can_go_forward
                    }
                })
            })
        };
        run.check(
            "tabs.navigate loads another page in the WebKit tab",
            went && titled("page") && page::has(&tab),
        );
        run.check(
            "tabs.back returns to the WebKit page before",
            can(true) && ask("tabs.back", serde_json::json!({})) && titled("Live"),
        );
        run.check(
            "tabs.forward goes to the WebKit page after",
            can(false) && ask("tabs.forward", serde_json::json!({})) && titled("page"),
        );
        let listed_live = || {
            let rows = h
                .app
                .answer_control("list_tabs", &serde_json::json!({}))
                .ok()?;
            let row = rows
                .as_array()?
                .iter()
                .find(|row| row["id"] == tab.as_str())?;
            row["live"].as_bool()
        };
        run.check(
            "the tab list calls an open WebKit page live",
            listed_live() == Some(true),
        );
        let front = h.new_tab(&format!("{base}/front"));
        h.sleep_background_tab(&tab);
        run.check(
            "an unloaded WebKit tab isn't live, and tabs.reload says it has no page",
            !page::has(&tab)
                && listed_live() == Some(false)
                && !ask("tabs.reload", serde_json::json!({})),
        );
        page::close(&front);
    }

    fn an_in_page_visit_after_back_from_the_cache_keeps_the_sites_icon(run: &mut Run) {
        let h = Harness::new();
        let base = serve();
        h.app
            .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
        let shop = format!("{base}/shop");
        let tab = h.new_tab(&shop);
        let state = h.state();
        let profile = state.engine_profile(&state.tab(tab.as_str()).expect("tab").profile_id);
        let icon_of = |url: &str| {
            h.state().history.get(&profile).and_then(|history| {
                history
                    .get(url)
                    .and_then(|entry| entry.row().favicon.map(str::to_owned))
            })
        };
        let icon = format!("{base}/shop.png");
        let loaded = until(&h, 15, || icon_of(&shop) == Some(icon.clone()));
        page::load(&tab, &format!("{base}/elsewhere"));
        let left = until(&h, 15, || title_of(&tab).as_deref() == Some("page"));
        page::go_back(&tab);
        let restored = until(&h, 15, || title_of(&tab).as_deref() == Some("Shop again"));
        run.check(
            "the WebKit page comes back from the back/forward cache instead of reloading",
            loaded && left && restored,
        );
        let item = format!("{base}/shop/item");
        let kept = until(&h, 15, || icon_of(&item) == Some(icon.clone()));
        run.check(
            "an in-page visit in a page back from the back/forward cache keeps the site's icon",
            kept,
        );
        page::close(&tab);
    }

    fn back_walks_the_pages_visited_in_webkit_once_across_an_engine_switch(run: &mut Run) {
        let h = Harness::new();
        let history = tempfile::tempdir().expect("a history folder");
        page::set_history_dir(Some(history.path().to_path_buf()));
        let base = serve();
        h.app
            .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
        let [a, b, c] = ["a", "b", "c"].map(|name| format!("{base}/{name}"));
        if let Some(tab) = moved_after_visiting(run, &h, &[&a, &b, &c]) {
            back_walks(run, &h, &tab, &[&b, &a]);
            page::close(&tab);
        }
        let [one, two] = ["one", "two"].map(|part| format!("{a}#{part}"));
        if let Some(tab) = moved_after_visiting(run, &h, &[&a, &one, &two]) {
            back_walks(run, &h, &tab, &[&one, &a]);
            page::close(&tab);
        }
        if let Some(tab) = moved_after_visiting(run, &h, &[&a, &b, &c]) {
            let released = until(&h, 15, || page::retiring_tabs().is_empty());
            let saved =
                page::history_saved_by(std::time::Instant::now() + Duration::from_secs(5)).finished;
            h.app.toggle_engine_of(&tab);
            let returned = settled_in(&h, &tab, PageEngine::Webkit, &c);
            let restored = page::pages_before(&tab) == [a.clone(), b.clone()];
            check_seen(
                run,
                &h,
                &tab,
                "the tab returns to WebKit, which restores its own pages",
                released && saved && returned && restored,
            );
            if returned {
                back_walks(run, &h, &tab, &[&b, &a]);
            }
            page::close(&tab);
        }
        page::set_history_dir(None);
    }

    fn a_reopened_webkit_tab_walks_back_through_the_pages_it_had(run: &mut Run) {
        let h = Harness::new();
        let base = serve();
        h.app
            .set_website_engine(&format!("{base}/"), Some(PageEngine::Webkit));
        let [a, b, c] = ["a", "b", "c"].map(|name| format!("{base}/{name}"));
        let (tab, visited) = opened_after_visiting(run, &h, &[&a, &b, &c]);
        h.act(Action::CloseTabs {
            tabs: vec![tab.clone()],
            last_closes_window: false,
        });
        let saved =
            page::history_saved_by(std::time::Instant::now() + Duration::from_secs(5)).finished;
        let outcome = h.act(Action::ReopenClosed { window: None });
        let (closed, reopened) = outcome.reopened_tabs.first().expect("a reopened tab");
        let restored = settled_in(&h, reopened, PageEngine::Webkit, &c)
            && page::pages_before(reopened) == [a.clone(), b.clone()];
        let keeps_its_own_list = h
            .state()
            .tab(reopened.as_str())
            .is_some_and(|listed| listed.page.pending_restore().is_none());
        check_seen(
            run,
            &h,
            reopened,
            "a closed WebKit tab reopens under a new id with the pages before it",
            visited && saved && *closed == tab && *reopened != tab && restored,
        );
        run.check(
            "the reopened tab's next wake reads its own pages, not the closed tab's",
            keeps_its_own_list,
        );
        back_walks(run, &h, reopened, &[&b, &a]);
        page::close(reopened);
    }

    fn settled_in(h: &Harness, tab: &TabId, engine: PageEngine, url: &str) -> bool {
        until(h, 15, || {
            let state = h.state();
            let there = state
                .tab(tab.as_str())
                .is_some_and(|listed| listed.url == url && !listed.live.loading);
            let shown = match engine {
                PageEngine::Webkit => page::web_of(tab).is_some_and(|web| {
                    page::current_url(&web) == url && !unsafe { web.isLoading() }
                }),
                PageEngine::Chromium => !page::has(tab) && h.app.engine_tab(tab).is_some(),
            };
            there && shown && h.app.queued_jobs() == 0
        })
    }

    fn check_seen(run: &mut Run, h: &Harness, tab: &TabId, name: &str, ok: bool) {
        if !ok {
            let state = h.state();
            let listed = state.tab(tab.as_str());
            eprintln!(
                "saw url {:?}, loading {:?}, Back {:?}, WebKit {:?} with {:?} before it, Chromium {:?}, {} jobs",
                listed.map(|listed| &listed.url),
                listed.map(|listed| listed.live.loading),
                listed.map(|listed| listed.live.can_go_back),
                page::web_of(tab).map(|web| page::current_url(&web)),
                page::pages_before(tab),
                h.app.engine_tab(tab),
                h.app.queued_jobs(),
            );
        }
        run.check(name, ok);
    }

    fn opened_after_visiting(run: &mut Run, h: &Harness, urls: &[&String]) -> (TabId, bool) {
        let tab = h.new_tab(urls[0]);
        let visited = urls.iter().enumerate().all(|(n, url)| {
            if n > 0 {
                page::load(&tab, url);
            }
            settled_in(h, &tab, PageEngine::Webkit, url)
        });
        check_seen(run, h, &tab, "each page opens in WebKit", visited);
        let (_, before) = urls.split_last().expect("a page");
        let listed = page::pages_before(&tab).iter().eq(before.iter().copied());
        check_seen(run, h, &tab, "WebKit lists the pages before", listed);
        (tab, visited)
    }

    fn moved_after_visiting(run: &mut Run, h: &Harness, urls: &[&String]) -> Option<TabId> {
        let (tab, visited) = opened_after_visiting(run, h, urls);
        let shown = urls.last().expect("a page");
        h.app.toggle_engine_of(&tab);
        let moved = visited && settled_in(h, &tab, PageEngine::Chromium, shown);
        check_seen(run, h, &tab, "the tab moves to Chromium", moved);
        if !moved {
            page::close(&tab);
        }
        moved.then_some(tab)
    }

    fn back_walks(run: &mut Run, h: &Harness, tab: &TabId, urls: &[&String]) {
        for url in urls {
            h.app.send(ardia_ui::HostCommand::GoBack(tab.clone()));
            let there = settled_in(h, tab, PageEngine::Webkit, url);
            check_seen(run, h, tab, "Back opens the page visited before", there);
        }
        let ended = until(h, 5, || {
            h.state()
                .tab(tab.as_str())
                .is_some_and(|listed| !listed.live.can_go_back)
        });
        check_seen(run, h, tab, "Back offers no page twice", ended);
    }

    fn a_close_the_webkit_page_queued_before_a_switch_to_chromium_leaves_the_tab_open(
        run: &mut Run,
    ) {
        let h = Harness::new();
        let tab = h.new_tab(SITE);
        let old_sink = sink_of(&tab).expect("the WebKit page's sink");
        h.act(Action::SetEngine {
            tab: tab.clone(),
            engine: Some(PageEngine::Chromium),
        });
        h.pump();
        run.check(
            "the tab left WebKit for Chromium",
            !page::has(&tab) && h.state().tab(tab.as_str()).is_some(),
        );
        old_sink(tab.clone(), WebKitEvent::WindowClose);
        h.pump();
        run.check(
            "a window.close() the old WebKit page queued doesn't close the tab after it moved to Chromium",
            h.state().tab(tab.as_str()).is_some(),
        );
    }

    fn a_popup_held_in_another_profiles_store_opens_fresh_in_the_tabs_store(run: &mut Run) {
        let h = Harness::new();
        let tab = h.new_tab(SITE);
        let home = h.state().tab(tab.as_str()).expect("tab").profile_id.clone();
        let work = h.profile("Work");
        h.act(Action::MoveTabsToProfile {
            tabs: vec![tab.clone()],
            profile: work.clone(),
            before: None,
            background: false,
        });
        h.pump();
        let state = h.state();
        let (held, _) = page::hold_worker_window(&state.engine_profile(&home)).expect("held");
        let popup_url = format!("{SITE}popup");
        let before: Vec<TabId> = state.tabs.keys().cloned().collect();
        let sink = sink_of(&tab).expect("the moved tab's sink");
        sink(
            tab.clone(),
            WebKitEvent::OpenPopup {
                held: held.clone(),
                url: popup_url,
                background: false,
                click: None,
            },
        );
        h.pump();
        h.pump();
        let state = h.state();
        let popup = state.tabs.keys().find(|id| !before.contains(id)).cloned();
        run.check("the popup gets a tab", popup.is_some());
        let popup = popup.expect("popup tab");
        run.check(
            "a popup held in Home's store isn't adopted by a Work tab",
            !page::holds(&held)
                && store_of(&popup) != store_for(&state, &home)
                && state.tab(popup.as_str()).map(|t| &t.profile_id) == Some(&work),
        );
        run.check(
            "the popup's tab opens fresh in Work's store",
            store_of(&popup) == store_for(&state, &work),
        );
        page::close(&popup);
        page::close(&tab);
    }

    fn an_audible_pinned_webkit_tab_retires_when_closed(run: &mut Run) {
        for quiet in [false, true] {
            let h = Harness::new();
            let tab = h.new_tab(PINNED);
            let other = h.new_tab(SITE);
            h.act(Action::PinTabs {
                tabs: vec![tab.clone()],
                pin: Some(ardia_state::model::TabPin::Row),
            });
            h.act(Action::ActivateTab { tab: tab.clone() });
            h.act(Action::UpdatePage {
                tab: tab.clone(),
                update: ardia_state::actions::PageUpdate {
                    audible: Some(true),
                    ..Default::default()
                },
            });
            h.pump();
            let old_web = page::web_of(&tab);
            let close = Action::CloseTabs {
                tabs: vec![tab.clone()],
                last_closes_window: false,
            };
            if quiet {
                futures::executor::block_on(ardia_app::scripting::run(
                    &h.app,
                    ardia_app::scripting::ScriptRequest::CloseTab {
                        tab: tab.to_string(),
                    },
                ))
                .expect("script close");
                h.pump();
            } else {
                h.act(close);
            }
            let state = h.state();
            let listed = state.tab(tab.as_str()).expect("tab");
            run.check(
                if quiet {
                    "quiet close retires an audible pinned WebKit tab and keeps it asleep"
                } else {
                    "close retires an audible pinned WebKit tab and keeps it asleep"
                },
                listed.page.kind == PageKind::Asleep
                    && !page::has(&tab)
                    && old_web.as_deref().is_some_and(closed),
            );
            drop(old_web);
            page::close(&other);
        }
    }

    fn removed(profile: &str) -> bool {
        let mut answer = page::remove_stores(vec![profile.to_owned()]);
        let give_up = std::time::Instant::now() + Duration::from_secs(10);
        while std::time::Instant::now() < give_up {
            if let Ok(Some(left)) = answer.try_recv() {
                return left.is_empty();
            }
            run_loop(Duration::from_millis(20));
        }
        false
    }

    fn saved_stores() -> Vec<String> {
        let found = std::rc::Rc::new(std::cell::RefCell::new(None));
        let answer = found.clone();
        let listed = block2::RcBlock::new(
            move |ids: std::ptr::NonNull<objc2_foundation::NSArray<objc2_foundation::NSUUID>>| {
                let ids = unsafe { ids.as_ref() };
                answer.replace(Some(
                    ids.iter().map(|id| id.UUIDString().to_string()).collect(),
                ));
            },
        );
        let _: () = unsafe {
            msg_send![class!(WKWebsiteDataStore), fetchAllDataStoreIdentifiers: &*listed]
        };
        let give_up = std::time::Instant::now() + Duration::from_secs(10);
        while found.borrow().is_none() && std::time::Instant::now() < give_up {
            run_loop(Duration::from_millis(20));
        }
        found.take().expect("WebKit's stores")
    }

    fn settles(h: &Harness, seconds: u64, done: impl Fn() -> bool) -> bool {
        let give_up = std::time::Instant::now() + Duration::from_secs(seconds);
        loop {
            let ended = autoreleasepool(|_| {
                run_loop(Duration::from_millis(50));
                h.pump();
                done()
            });
            if ended || std::time::Instant::now() >= give_up {
                return ended;
            }
        }
    }

    fn deleting_a_profile_removes_its_webkit_store(run: &mut Run, held: bool) {
        let h = Harness::new();
        h.engine
            .set_service_handler("ac_profile_data_delete", |_, _| {
                Ok(serde_json::json!({ "deleted": true }))
            });
        let work = h.profile("Work");
        let key = h.state().engine_profile(&work);
        let (id, web) = autoreleasepool(|_| {
            let base = serve();
            h.app.set_website_engine(&base, Some(PageEngine::Webkit));
            let tab = NewTab {
                url: Some(format!("{base}/live")),
                profile: Some(work.clone()),
                ..NewTab::default()
            };
            let window = h.window();
            let tab = h.act(Action::NewTab { window, tab }).tab.expect("tab");
            settles(&h, 15, || title_of(&tab).as_deref() == Some("Live"));
            let web = page::web_of(&tab).expect("a page");
            let id = unsafe { web.configuration().websiteDataStore().identifier() };
            let id = id.expect("a saved store").UUIDString().to_string();
            (id, held.then_some(web))
        });
        let saved = || saved_stores().contains(&id);
        run.check("a WebKit page saves its data on disk", saved());
        let says_later = || {
            h.state().windows.values().any(|window| {
                let mut toasts = window.chrome.toasts.iter();
                toasts.any(|toast| toast.message.contains("when you restart Ardia"))
            })
        };
        autoreleasepool(|_| h.act(Action::DeleteProfile { profile: work }));
        if held {
            settles(&h, 15, says_later);
            run.check(
                "a store that is still open stays, and Ardia says its data goes at the next launch",
                says_later() && saved(),
            );
            drop(web);
            settles(&h, 10, || removed(&key));
            run.check("it can be removed once it is let go", !saved());
        } else {
            settles(&h, 15, || !saved() || says_later());
            run.check(
                "deleting a profile removes the data its WebKit pages left",
                !saved() && !says_later(),
            );
        }
    }

    pub fn run() -> i32 {
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let _: bool = msg_send![app, setActivationPolicy: 2isize];
        }
        let mut run = Run {
            failures: Vec::new(),
            passed: 0,
        };
        run.check(
            "asking to remove a store before anything used WebKit is safe",
            removed("never-made"),
        );
        deleting_a_profile_removes_its_webkit_store(&mut run, false);
        deleting_a_profile_removes_its_webkit_store(&mut run, true);
        a_moved_tab_reopens_in_the_new_profiles_store(&mut run);
        an_unloaded_pinned_tab_closes_its_page_and_reopens_at_its_pinned_url(&mut run);
        an_audible_pinned_webkit_tab_retires_when_closed(&mut run);
        scripted_navigation_recovers_background_webkit_media(&mut run, PageEngine::Webkit, false);
        scripted_navigation_recovers_background_webkit_media(&mut run, PageEngine::Chromium, false);
        scripted_navigation_recovers_background_webkit_media(&mut run, PageEngine::Webkit, true);
        scripted_navigation_recovers_background_chromium_media(&mut run, PageEngine::Webkit, false);
        scripted_navigation_recovers_background_chromium_media(
            &mut run,
            PageEngine::Chromium,
            false,
        );
        scripted_navigation_recovers_background_chromium_media(
            &mut run,
            PageEngine::Chromium,
            true,
        );
        an_event_from_the_page_before_a_move_is_not_applied_after_it(&mut run);
        a_popup_held_in_another_profiles_store_opens_fresh_in_the_tabs_store(&mut run);
        a_close_the_webkit_page_queued_before_a_switch_to_chromium_leaves_the_tab_open(&mut run);
        a_closing_page_answers_its_waiting_popup_decision(&mut run);
        a_clicked_link_moves_its_page_and_leaves_the_next_click_alone(&mut run);
        a_bookmarklet_runs_in_a_webkit_pages_own_world(&mut run);
        a_private_tab_closed_right_after_loading_writes_no_tab_history(&mut run);
        a_webkit_page_that_retitles_itself_keeps_one_history_visit_per_load(&mut run);
        an_in_page_visit_after_back_from_the_cache_keeps_the_sites_icon(&mut run);
        the_control_socket_steers_a_webkit_page_as_the_toolbar_does(&mut run);
        a_reopened_webkit_tab_walks_back_through_the_pages_it_had(&mut run);
        back_walks_the_pages_visited_in_webkit_once_across_an_engine_switch(&mut run);
        eprintln!("{} passed, {} failed", run.passed, run.failures.len());
        i32::from(!run.failures.is_empty())
    }
}
