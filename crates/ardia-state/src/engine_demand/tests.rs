use super::*;
use crate::actions::{Action, NewTab, PageUpdate};
use crate::ids::{IdGen, TabId, WindowId};
use crate::model::TabPage;
use crate::persistence::session::SessionData;
use crate::platform::Platform;
use crate::profiles::Profile;
use crate::settings::EngineMode;
use crate::windows::WindowKind;
use ardia_theme::ProfileColor;

const SITE: &str = "https://site.example/";
const HISTORY: &str = "ardia://history";
const FLAGS: &str = "ardia://flags";
const BLANK: &str = "about:blank";

const DRAWN_BY_THE_SHELL: [&str; 11] = [
    "",
    BLANK,
    "ardia://newtab",
    "ardia://newtab/?x",
    "chrome://newtab/",
    "ardia://settings",
    HISTORY,
    "ardia://history?q=rust",
    "ardia://bookmarks",
    "ardia://downloads",
    "ardia://plugin/pdf-viewer/open",
];

const CHROMIUM_ONLY: [&str; 11] = [
    FLAGS,
    "ardia://settings/cookies",
    "ardia://release-notes",
    "chrome://version",
    "about:version",
    "devtools://devtools/bundled/inspector.html",
    "chrome-extension://abcdefghijklmnopabcdefghijklmnop/popup.html",
    "chrome-extension://abcdefghijklmnopabcdefghijklmnop/options.html",
    "chrome-untrusted://print/",
    "view-source:https://site.example/",
    "https://chromewebstore.google.com/detail/x",
];

const PDF: &str = "https://site.example/paper.pdf";
const WEB: [&str; 3] = [SITE, "file:///tmp/report.pdf", PDF];

fn on(platform: Platform) -> PlatformCapabilities {
    PlatformCapabilities::for_os(platform)
}

fn fresh() -> BrowserState {
    BrowserState::from_session(SessionData::fresh(Default::default()), 1)
}

fn tab_in(profile: &ProfileId, url: &str) -> Tab {
    Tab::new(
        TabId::from("t".to_owned()),
        WindowId::from("w".to_owned()),
        profile.clone(),
        url,
        1,
    )
}

fn tab_at(url: &str) -> Tab {
    tab_in(&ProfileId::default_profile(), url)
}

struct Case {
    os: Platform,
    mode: EngineMode,
    own: Option<PageEngine>,
    awake: bool,
    native_pdf: bool,
}

fn every_case(url: &str, mut check: impl FnMut(&Case, EngineRequirement)) {
    let holder = TabId::from("holder".to_owned());
    let kinds = [
        PageKind::Idle,
        PageKind::Asleep,
        PageKind::Frozen { holder },
        PageKind::Loaded,
        PageKind::Adopted,
    ];
    let mut state = fresh();
    for &mode in EngineMode::ALL {
        Arc::make_mut(&mut state.settings).engine_mode = mode;
        for own in [None, Some(PageEngine::Webkit), Some(PageEngine::Chromium)] {
            for kind in &kinds {
                let mut tab = tab_at(url);
                tab.engine = own;
                tab.page = TabPage {
                    kind: kind.clone(),
                    ..TabPage::LOADED
                };
                for os in Platform::ALL {
                    for shown in [false, true] {
                        for native_pdf in [false, true] {
                            let view = TabView {
                                shown,
                                native_pdf,
                                committed: tab.page.navigation_seq(),
                            };
                            let case = Case {
                                os,
                                mode,
                                own,
                                awake: tab.page.has_page() || (shown && *kind == PageKind::Idle),
                                native_pdf,
                            };
                            check(&case, EngineRequirement::of_tab(&state, on(os), &tab, view));
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_page_the_shell_draws_never_needs_an_engine() {
    for url in DRAWN_BY_THE_SHELL {
        every_case(url, |_, needs| {
            assert_eq!(needs, EngineRequirement::None, "{url}")
        });
    }
}

#[test]
fn a_chromium_page_needs_chromium_whenever_it_is_awake() {
    for url in CHROMIUM_ONLY {
        every_case(url, |case, needs| {
            let expected = if case.awake {
                EngineRequirement::Chromium
            } else {
                EngineRequirement::None
            };
            assert_eq!(needs, expected, "{url}");
        });
    }
}

#[test]
fn a_web_page_follows_its_engine_and_falls_back_to_chromium_without_webkit() {
    for url in WEB {
        every_case(url, |case, needs| {
            let webkit = case.mode == EngineMode::Webkit
                || (case.mode == EngineMode::Automatic && case.own == Some(PageEngine::Webkit));
            let expected = match (case.awake && !case.native_pdf, webkit && case.os.is_mac()) {
                (false, _) => EngineRequirement::None,
                (true, true) => EngineRequirement::WebKit,
                (true, false) => EngineRequirement::Chromium,
            };
            assert_eq!(needs, expected, "{url} on {:?}", case.os);
        });
    }
}

#[test]
fn a_surface_outside_the_tabs_is_judged_by_its_address() {
    let mut settings = Settings {
        page_engine: PageEngine::Webkit,
        ..Settings::default()
    };
    for &mode in EngineMode::ALL {
        settings.engine_mode = mode;
        for os in Platform::ALL {
            let needs = |url| {
                EngineRequirement::of_surface(&settings, on(os), url, |section| {
                    section.eq_ignore_ascii_case("general")
                })
            };
            for url in DRAWN_BY_THE_SHELL {
                assert_eq!(needs(url), EngineRequirement::None, "{url}");
            }
            for url in CHROMIUM_ONLY {
                assert_eq!(needs(url), EngineRequirement::Chromium, "{url}");
            }
            let webkit = os.is_mac() && mode != EngineMode::Chromium;
            let expected = if webkit {
                EngineRequirement::WebKit
            } else {
                EngineRequirement::Chromium
            };
            assert_eq!(needs(SITE), expected);
        }
    }
}

#[test]
fn a_settings_section_needs_nothing_only_when_the_caller_draws_it() {
    let settings = Settings::default();
    for os in Platform::ALL {
        let needs = |url, drawn: &[&str]| {
            EngineRequirement::of_surface(&settings, on(os), url, |section| {
                drawn.contains(&section.to_lowercase().as_str())
            })
        };
        for url in [
            "ardia://settings/general",
            "ardia://settings/General/",
            "ardia://settings/general?from=menu#top",
        ] {
            assert_eq!(needs(url, &["general"]), EngineRequirement::None, "{url}");
            assert_eq!(needs(url, &[]), EngineRequirement::Chromium, "{url}");
        }
        assert_eq!(
            needs("ardia://settings/cookies", &["general"]),
            EngineRequirement::Chromium
        );
        for url in CHROMIUM_ONLY {
            if url != "ardia://settings/cookies" {
                let all = EngineRequirement::of_surface(&settings, on(os), url, |_| true);
                assert_eq!(all, EngineRequirement::Chromium, "{url}");
            }
        }
    }
}

fn mac_need(tab: &Tab) -> EngineRequirement {
    EngineRequirement::of_tab(&fresh(), on(Platform::Mac), tab, TabView::default())
}

#[test]
fn a_blank_page_another_page_opened_keeps_its_engine() {
    for url in ["", BLANK] {
        let mut popup = tab_at(url);
        popup.page = TabPage::ADOPTED;
        popup.live.opened_by_page = true;
        assert_eq!(mac_need(&popup), EngineRequirement::Chromium, "{url:?}");
        popup.page.made_by = Some(PageEngine::Webkit);
        assert_eq!(mac_need(&popup), EngineRequirement::WebKit, "{url:?}");
    }
}

#[test]
fn a_page_reached_after_the_last_typed_address_still_counts() {
    for typed in [HISTORY, BLANK] {
        let mut tab = tab_at(typed);
        tab.url = SITE.to_owned();
        assert_eq!(mac_need(&tab), EngineRequirement::Chromium, "{typed}");
        tab.engine = Some(PageEngine::Webkit);
        assert_eq!(mac_need(&tab), EngineRequirement::WebKit, "{typed}");
        tab.url = FLAGS.to_owned();
        assert_eq!(mac_need(&tab), EngineRequirement::Chromium, "{typed}");
    }
}

#[test]
fn a_new_tab_waiting_for_an_extensions_page_needs_chromium() {
    let mut tab = tab_at("");
    tab.page = TabPage::LOADED;
    assert_eq!(mac_need(&tab), EngineRequirement::None);
    tab.live.new_tab_home = Some(NewTabHome::WaitingForExtension);
    assert_eq!(mac_need(&tab), EngineRequirement::Chromium);
}

#[test]
fn a_native_pdf_stops_counting_once_its_tab_goes_somewhere_else() {
    let view = TabView {
        shown: true,
        native_pdf: true,
        ..TabView::default()
    };
    let need = |tab: &Tab| EngineRequirement::of_tab(&fresh(), on(Platform::Linux), tab, view);
    let mut tab = tab_at(PDF);
    assert_eq!(need(&tab), EngineRequirement::None);
    tab.page = TabPage::LOADED;
    tab.live.loading = true;
    assert_eq!(need(&tab), EngineRequirement::Chromium);
    tab.live.loading = false;
    assert_eq!(need(&tab), EngineRequirement::None);
    tab.page.request(SITE);
    tab.live.navigation = Some(SITE.to_owned());
    assert_eq!(need(&tab), EngineRequirement::Chromium);
    tab.live.navigation = None;
    assert_eq!(need(&tab), EngineRequirement::Chromium);
}

#[test]
fn a_native_pdf_reached_from_another_page_needs_nothing_once_its_request_commits() {
    let ids = IdGen::with_launch("engine-demand-pdf");
    for typed in [
        SITE,
        HISTORY,
        BLANK,
        FLAGS,
        "https://chromewebstore.google.com/",
    ] {
        let mut state = fresh();
        let open = Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: Some(SITE.into()),
            frame: None,
        };
        let window = state.apply(open, 2, &ids).expect("a window").window;
        let window = window.expect("its id");
        let id = state.active_tab(window.as_str()).expect("a tab").id.clone();
        let go = |state: &mut BrowserState, url: &str| {
            let action = Action::Navigate {
                tab: id.clone(),
                input: url.to_owned(),
            };
            state.apply(action, 3, &ids).expect("a navigation");
        };
        let report = |state: &mut BrowserState, url: Option<&str>, loading: bool| {
            let action = Action::UpdatePage {
                tab: id.clone(),
                update: PageUpdate {
                    url: url.map(str::to_owned),
                    loading: Some(loading),
                    ..PageUpdate::default()
                },
            };
            state.apply(action, 4, &ids).expect("a page update");
        };
        let need = |state: &BrowserState, committed: Option<u64>| {
            let view = TabView {
                shown: true,
                native_pdf: true,
                committed,
            };
            EngineRequirement::of_tab(state, on(Platform::Linux), &state.tabs[&id], view)
        };

        go(&mut state, typed);
        report(&mut state, Some(PDF), false);
        let arrived = state.tabs[&id].page.navigation_seq();
        assert!(arrived.is_some(), "{typed}");
        assert_eq!(need(&state, None), EngineRequirement::Chromium, "{typed}");
        assert_eq!(need(&state, arrived), EngineRequirement::None, "{typed}");

        report(&mut state, None, true);
        assert_eq!(need(&state, arrived), EngineRequirement::Chromium);
        report(&mut state, None, false);
        assert_eq!(need(&state, arrived), EngineRequirement::None);

        report(&mut state, Some("view-source:https://site.example/"), false);
        assert_eq!(need(&state, arrived), EngineRequirement::Chromium);
        report(&mut state, Some(PDF), false);
        assert_eq!(need(&state, arrived), EngineRequirement::None);

        go(&mut state, SITE);
        assert_eq!(need(&state, arrived), EngineRequirement::Chromium);
        report(&mut state, Some(PDF), false);
        assert_eq!(state.tabs[&id].live.navigation, None);
        assert_eq!(
            need(&state, arrived),
            EngineRequirement::Chromium,
            "a late report of the PDF doesn't finish the next request"
        );
    }
}

#[test]
fn a_profile_answers_for_every_profile_on_the_same_data() {
    let mut state = fresh();
    let work = ProfileId::new("work");
    let twin = ProfileId::new("twin");
    let folder = ProfileId::new("Profile work");
    let other = ProfileId::new("other");
    for id in [&work, &twin, &folder, &other] {
        let mut profile = Profile::new(id.clone(), "Profile", ProfileColor::Green, 1);
        if *id == twin {
            profile.data_id = Some("work".into());
        }
        Arc::make_mut(&mut state.profiles).insert(id.clone(), Arc::new(profile));
    }
    let private = ProfileId::incognito(&WindowId::from("w".to_owned()), &work);
    for open_in in [&work, &twin, &folder, &private] {
        let tab = tab_in(open_in, SITE);
        let mut state = state.clone();
        state.tabs = Arc::new(Default::default());
        Arc::make_mut(&mut state.tabs).insert(tab.id.clone(), Arc::new(tab));
        for asked in [&work, &twin, &folder, &private, &other] {
            let demand =
                ProfileEngineDemand::of_profile(&state, on(Platform::Linux), asked, |_| {
                    TabView::default()
                });
            assert_eq!(
                demand.needs_chromium_at_boot(),
                *asked != other,
                "{open_in} open, {asked} asked"
            );
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Go(&'static str),
    Commit,
    NewTab,
    First,
    SleepAll,
    Close,
    ToWebkit,
}

const STEPS: [Step; 10] = [
    Step::Go(SITE),
    Step::Go(HISTORY),
    Step::Go(FLAGS),
    Step::Go(BLANK),
    Step::Commit,
    Step::NewTab,
    Step::First,
    Step::SleepAll,
    Step::Close,
    Step::ToWebkit,
];

struct Walk {
    ids: IdGen,
    window: WindowId,
}

impl Walk {
    fn action(&self, state: &BrowserState, step: Step) -> Option<Action> {
        let tab = state.active_tab(self.window.as_str())?;
        let id = tab.id.clone();
        Some(match step {
            Step::Go(url) => Action::Navigate {
                tab: id,
                input: url.to_owned(),
            },
            Step::Commit => Action::UpdatePage {
                tab: id,
                update: PageUpdate {
                    url: Some(tab.page.navigation()?.to_owned()),
                    ..PageUpdate::default()
                },
            },
            Step::NewTab => Action::NewTab {
                window: self.window.clone(),
                tab: NewTab::default(),
            },
            Step::First => Action::ActivateTab {
                tab: state.tabs.first()?.0.clone(),
            },
            Step::SleepAll => Action::SleepTabs {
                tabs: state.tabs.keys().cloned().collect(),
            },
            Step::Close => Action::CloseTabs {
                tabs: vec![id],
                last_closes_window: false,
            },
            Step::ToWebkit => Action::SetEngine {
                tab: id,
                engine: Some(PageEngine::Webkit),
            },
        })
    }

    fn wants_chromium(&self, state: &BrowserState, os: Platform) -> bool {
        let active = state.active_tab(self.window.as_str()).map(|tab| &tab.id);
        state.tabs.values().any(|tab| {
            let loads = tab.page.kind == PageKind::Idle
                && (active == Some(&tab.id) || tab.live.navigation.is_some());
            let on_webkit = os.is_mac() && tab.engine == Some(PageEngine::Webkit);
            let at = |url: &str| {
                tab.url == url
                    || tab.page.navigation() == Some(url)
                    || tab.live.navigation.as_deref() == Some(url)
            };
            (tab.page.has_page() || loads) && (at(FLAGS) || (at(SITE) && !on_webkit))
        })
    }

    fn check(&self, state: &BrowserState, running: &mut [bool; 2], path: &[Step]) {
        let active = state.active_tab(self.window.as_str()).map(|tab| &tab.id);
        for (os, running) in [Platform::Mac, Platform::Linux].into_iter().zip(running) {
            let demand =
                ProfileEngineDemand::of_tabs(state, on(os), state.tabs.values(), |tab| TabView {
                    shown: active == Some(&tab.id),
                    ..TabView::default()
                });
            let wanted = self.wants_chromium(state, os);
            let expected = match (wanted, *running) {
                (true, false) => DemandTransition::SpawnChromium,
                (false, true) => DemandTransition::EligibleForEviction,
                (true, true) | (false, false) => DemandTransition::KeepIdle,
            };
            assert_eq!(demand.transition(*running), expected, "{os:?} {path:?}");
            assert_eq!(demand.needs_chromium_at_boot(), wanted, "{os:?} {path:?}");
            *running = wanted;
        }
    }

    fn explore(
        &self,
        state: &BrowserState,
        running: [bool; 2],
        path: &mut Vec<Step>,
        seen: &mut [bool; 2],
    ) {
        if path.len() == 4 {
            return;
        }
        for step in STEPS {
            let Some(action) = self.action(state, step) else {
                continue;
            };
            let mut next = state.clone();
            if next
                .apply(action, 10 + path.len() as i64, &self.ids)
                .is_err()
            {
                continue;
            }
            path.push(step);
            let mut after = running;
            self.check(&next, &mut after, path);
            seen[0] |= !running[1] && after[1];
            seen[1] |= running[1] && !after[1];
            self.explore(&next, after, path, seen);
            path.pop();
        }
    }
}

#[test]
fn every_four_steps_spawn_chromium_only_for_its_pages_and_release_it_after_them() {
    let ids = IdGen::with_launch("engine-demand");
    let mut state = fresh();
    let open = Action::OpenWindow {
        kind: WindowKind::Main,
        profile: None,
        url: Some(HISTORY.into()),
        frame: None,
    };
    let window = state.apply(open, 2, &ids).expect("a window").window;
    let walk = Walk {
        ids,
        window: window.expect("its id"),
    };
    let mut running = [false; 2];
    walk.check(&state, &mut running, &[]);
    assert_eq!(running, [false; 2], "a native page boots without Chromium");
    let mut seen = [false; 2];
    walk.explore(&state, running, &mut Vec::new(), &mut seen);
    assert_eq!(
        seen, [true; 2],
        "the walk both spawns and releases Chromium"
    );
}
