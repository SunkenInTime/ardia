use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use engine::{Services, TabCommand};
use state::{BrowserState, TabId, WindowId};
use ui::UiHost as _;
use ui::media::session::Playback;
use ui::site::model::AUTO_PIP;

use crate::coordinator::AppCoordinator;

const APP_DECIDES_POP_OUTS: bool = platform::HostCapabilities::current().app_pops_out_videos();

const LONGEST_OPENING: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Asking(u64),
    Sent(Instant),
    Open,
    Closing,
}

impl Stage {
    fn is_opening(self, now: Instant) -> bool {
        matches!(self, Stage::Sent(at) if now.saturating_duration_since(at) < LONGEST_OPENING)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    Open(u64),
    Close,
}

#[derive(Debug, Default)]
pub(crate) struct PopOuts {
    in_sight: HashSet<TabId>,
    ours: HashMap<TabId, Stage>,
    asked: u64,
    app_in_front: Option<bool>,
}

impl PopOuts {
    fn front_changed(&mut self, in_front: bool) -> bool {
        self.app_in_front.replace(in_front) != Some(in_front)
    }

    fn step(&mut self, tab: &TabId, seen: bool, wanted: bool, open: bool, now: Instant) -> Step {
        let stage = self.ours.get(tab).copied();
        let opening = stage.is_some_and(|stage| stage.is_opening(now));
        let closing = open && stage == Some(Stage::Closing);
        if seen {
            self.in_sight.insert(tab.clone());
            if closing || (opening && !open) {
                return Step::Nothing;
            }
            if open && matches!(stage, Some(Stage::Sent(_) | Stage::Open)) {
                self.ours.insert(tab.clone(), Stage::Closing);
                return Step::Close;
            }
            self.ours.remove(tab);
            return Step::Nothing;
        }
        if closing {
            return Step::Nothing;
        }
        let left = self.in_sight.remove(tab);
        if !wanted && matches!(stage, Some(Stage::Asking(_))) {
            self.ours.remove(tab);
        }
        if !left || !wanted || open || opening {
            return Step::Nothing;
        }
        self.asked += 1;
        self.ours.insert(tab.clone(), Stage::Asking(self.asked));
        Step::Open(self.asked)
    }

    fn may_open(&mut self, tab: &TabId, asked: u64, allowed: bool, now: Instant) -> bool {
        if self.ours.get(tab) != Some(&Stage::Asking(asked)) {
            return false;
        }
        if allowed && !self.in_sight.contains(tab) {
            self.ours.insert(tab.clone(), Stage::Sent(now));
            return true;
        }
        self.ours.remove(tab);
        false
    }

    pub(crate) fn reported(&mut self, tab: &TabId, active: bool, now: Instant) {
        match (self.ours.get_mut(tab), active) {
            (Some(stage), true) if stage.is_opening(now) => *stage = Stage::Open,
            (Some(Stage::Asking(_) | Stage::Sent(_)), true)
            | (Some(Stage::Open | Stage::Closing), false) => {
                self.ours.remove(tab);
            }
            _ => {}
        }
    }

    fn keep_only(&mut self, live: impl Fn(&TabId) -> bool) {
        self.in_sight.retain(&live);
        self.ours.retain(|tab, _| live(tab));
    }
}

fn blocked_on_site(settings: &serde_json::Value) -> bool {
    let rule = settings.get("settings").unwrap_or(settings).get(AUTO_PIP);
    rule.is_some_and(|rule| {
        rule.get("isDefault").and_then(serde_json::Value::as_bool) == Some(false)
            && rule.get("value").and_then(serde_json::Value::as_str) == Some("block")
    })
}

impl AppCoordinator {
    pub(crate) fn note_front_for_pop_outs(&self, in_front: bool) {
        if APP_DECIDES_POP_OUTS && self.bridge.lock().media.pop_outs.front_changed(in_front) {
            self.post(Self::reconsider_pop_outs);
        }
    }

    fn window_in_sight(&self, window: &WindowId) -> bool {
        crate::host_window::backend::geometry(self, window)
            .is_none_or(|geometry| geometry.is_visible() && !geometry.is_miniaturized())
    }

    pub(crate) fn ask_to_reconsider_pop_outs(&self) {
        if APP_DECIDES_POP_OUTS {
            self.post(Self::reconsider_pop_outs);
        }
    }

    pub(crate) fn reconsider_pop_outs(&self) {
        if !APP_DECIDES_POP_OUTS || self.is_shutting_down() {
            return;
        }
        let state = self.shown_state();
        let steps = self.pop_out_steps(&state);
        for (tab, step) in steps {
            match step {
                Step::Nothing => {}
                Step::Open(asked) => self.pop_out(&state, tab, asked),
                Step::Close => self.with_media_tab(&tab, TabCommand::ExitPictureInPicture),
            }
        }
    }

    fn pop_out_steps(&self, state: &BrowserState) -> Vec<(TabId, Step)> {
        let playing: Vec<(TabId, bool)> = {
            let bridge = self.bridge.lock();
            let sessions = &bridge.media.book.sessions;
            let between_videos = bridge.media.pop_outs.ours.keys();
            sessions
                .iter()
                .filter(|(tab, _)| !crate::webkit::page::has(tab))
                .map(|(tab, session)| {
                    let playing =
                        session.now.has_video && session.now.playback == Playback::Playing;
                    (tab.clone(), playing)
                })
                .chain(
                    between_videos
                        .filter(|tab| !sessions.contains_key(*tab))
                        .map(|tab| (tab.clone(), false)),
                )
                .collect()
        };
        let enabled = state.settings.auto_picture_in_picture;
        let sights: Vec<(TabId, bool, bool)> = playing
            .into_iter()
            .filter_map(|(tab, playing)| {
                let listed = state.tab(tab.as_str())?;
                let window = state.window(listed.window_id.as_str())?;
                let seen = crate::reconcile::shown_tabs(state, window).contains(&tab)
                    && self.window_in_sight(&window.id);
                let page_fills_a_screen = state.fullscreen_tab(window.id.as_str()).is_some();
                Some((tab, seen, playing && enabled && !page_fills_a_screen))
            })
            .collect();
        let now = self.clock_now();
        let mut bridge = self.bridge.lock();
        let media = &mut bridge.media;
        let ours = &media.pop_outs.ours;
        let by_hand = (media.book.pip_open.iter()).any(|tab| !ours.contains_key(tab));
        media
            .pop_outs
            .keep_only(|tab| sights.iter().any(|(listed, ..)| listed == tab));
        sights
            .into_iter()
            .map(|(tab, seen, wanted)| {
                let open = media.book.pip_open.contains(&tab);
                let wanted = wanted && !by_hand;
                let step = media.pop_outs.step(&tab, seen, wanted, open, now);
                (tab, step)
            })
            .collect()
    }

    fn pop_out(&self, state: &BrowserState, tab: TabId, asked: u64) {
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let url = listed.url.clone();
        let rules = webkit::site_settings::origin_of(&url).map(|origin| {
            let (engine, dir) = (self.engine(), self.service_profile_dir(&listed.profile_id));
            engine.zip(dir).map(|(engine, dir)| {
                Services::new(engine.as_ref(), &dir)
                    .sites()
                    .settings(&origin)
            })
        });
        let me = self.weak();
        self.spawn(async move {
            let allowed = match rules {
                None => true,
                Some(None) => false,
                Some(Some(rules)) => rules.await.is_ok_and(|rules| !blocked_on_site(&rules)),
            };
            let Some(me) = me.upgrade() else {
                return;
            };
            let state = me.shown_state();
            let same_page = state.tab(tab.as_str()).is_some_and(|now| now.url == url);
            let allowed = allowed && same_page && state.settings.auto_picture_in_picture;
            let now = me.clock_now();
            let opens = me
                .bridge
                .lock()
                .media
                .pop_outs
                .may_open(&tab, asked, allowed, now);
            if opens {
                me.send(ui::host::HostCommand::EnterPip(tab));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> TabId {
        TabId::from("video")
    }

    fn playing_video() -> ui::media::session::NowPlaying {
        let mut now = ui::media::session::NowPlaying::default();
        now.has_video = true;
        now.playback = Playback::Playing;
        now
    }

    struct Watched {
        pops: PopOuts,
        tab: TabId,
        now: Instant,
    }

    impl Watched {
        fn new() -> Self {
            Self {
                pops: PopOuts::default(),
                tab: tab(),
                now: Instant::now(),
            }
        }

        fn step(&mut self, seen: bool, wanted: bool, open: bool) -> Step {
            self.pops.step(&self.tab, seen, wanted, open, self.now)
        }

        fn leave(&mut self) -> u64 {
            self.step(true, true, false);
            match self.step(false, true, false) {
                Step::Open(asked) => asked,
                other => panic!("{other:?}"),
            }
        }

        fn may_open(&mut self, asked: u64, allowed: bool) -> bool {
            self.pops.may_open(&self.tab, asked, allowed, self.now)
        }

        fn reported(&mut self, active: bool) {
            self.pops.reported(&self.tab, active, self.now);
        }
    }

    #[test]
    fn a_playing_video_pops_out_when_it_leaves_sight_and_goes_back_in_after() {
        let mut video = Watched::new();
        for _ in 0..2 {
            let asked = video.leave();
            assert_eq!(video.step(false, true, false), Step::Nothing);
            assert!(video.may_open(asked, true));
            assert_eq!(video.step(false, true, false), Step::Nothing);
            video.reported(true);
            assert_eq!(video.step(false, true, true), Step::Nothing);
            assert_eq!(video.step(true, true, true), Step::Close);
            video.reported(false);
            assert_eq!(video.step(true, true, false), Step::Nothing);
        }
    }

    #[test]
    fn a_return_before_the_window_is_there_still_closes_it() {
        let mut video = Watched::new();
        let asked = video.leave();
        assert!(video.may_open(asked, true));
        assert_eq!(video.step(true, true, false), Step::Nothing);
        video.reported(true);
        assert_eq!(video.step(true, true, true), Step::Close);

        let asked = video.leave();
        assert!(video.may_open(asked, true));
        assert_eq!(video.step(true, true, false), Step::Nothing);
        video.now += LONGEST_OPENING;
        assert_eq!(video.step(true, true, false), Step::Nothing);
        assert_eq!(
            video.step(true, true, true),
            Step::Nothing,
            "one opened by hand long after is left alone"
        );
    }

    #[test]
    fn one_opened_by_hand_after_a_failed_attempt_stays_open_on_return() {
        let mut video = Watched::new();
        let asked = video.leave();
        assert!(video.may_open(asked, true));
        video.now += LONGEST_OPENING;
        assert_eq!(video.step(false, true, false), Step::Nothing);
        video.reported(true);
        assert_eq!(video.step(false, true, true), Step::Nothing);
        assert_eq!(video.step(true, true, true), Step::Nothing);
    }

    #[test]
    fn an_answer_opens_only_the_attempt_it_was_asked_for_and_only_while_away() {
        let mut video = Watched::new();
        let asked = video.leave();
        assert_eq!(video.step(true, true, false), Step::Nothing);
        assert!(!video.may_open(asked, true), "back before the answer");

        let first = video.leave();
        let second = video.leave();
        assert!(!video.may_open(first, true), "an older attempt");
        assert!(!video.may_open(second, false), "blocked or unreadable");
        assert!(!video.may_open(second, true), "answered once");

        let asked = video.leave();
        assert_eq!(video.step(false, false, false), Step::Nothing);
        assert!(!video.may_open(asked, true), "switched off meanwhile");

        let asked = video.leave();
        video.reported(true);
        assert!(!video.may_open(asked, true), "opened by hand meanwhile");
        assert_eq!(video.step(true, true, true), Step::Nothing);
    }

    #[test]
    fn one_closed_while_away_stays_closed_until_its_tab_was_seen_again() {
        let mut video = Watched::new();
        let asked = video.leave();
        assert!(video.may_open(asked, true));
        video.reported(true);
        video.reported(false);
        assert_eq!(video.step(false, true, false), Step::Nothing);
        video.leave();
    }

    #[test]
    fn what_was_not_playing_or_was_opened_by_hand_is_left_alone() {
        let mut video = Watched::new();
        video.step(true, false, false);
        assert_eq!(video.step(false, false, false), Step::Nothing);
        assert_eq!(video.step(false, true, false), Step::Nothing);
        video.step(true, true, true);
        assert_eq!(video.step(false, true, true), Step::Nothing);
        assert_eq!(video.step(true, true, true), Step::Nothing);
    }

    #[test]
    fn a_page_between_two_videos_still_owns_the_pop_out_it_was_given() {
        let engine = std::sync::Arc::new(engine::MockBrowserEngine::started());
        let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
            state::ids::IdGen::with_launch("between-videos"),
        ));
        let app = AppCoordinator::new(store, engine, crate::CoordinatorConfig::default());
        let window = app
            .dispatch_action(state::Action::OpenWindow {
                kind: state::windows::WindowKind::Main,
                profile: None,
                url: Some("https://video.example/".into()),
                frame: None,
            })
            .unwrap()
            .window
            .unwrap();
        let video = app.shown_state().window(window.as_str()).unwrap().tab_ids[0].clone();
        {
            let mut bridge = app.bridge.lock();
            bridge
                .media
                .pop_outs
                .ours
                .insert(video.clone(), Stage::Open);
            bridge.media.book.pip_open.insert(video.clone());
        }
        assert_eq!(
            app.pop_out_steps(&app.shown_state()),
            [(video, Step::Close)],
            "no session, back in sight"
        );
    }

    #[test]
    fn one_opened_by_hand_from_another_tab_is_never_replaced() {
        use crate::extension_windows::tests::{new_tab, settle, world_on};
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _engine, home) = world_on(true, engine::EngineBackend::Windows);
        let by_hand = new_tab(&app, &home, "https://first.example/");
        let playing = new_tab(&app, &home, "https://second.example/");
        settle(&app);
        {
            let mut bridge = app.bridge.lock();
            let now = playing_video();
            let session = ui::media::session::Session {
                now,
                played_at: 1.0,
            };
            let book = &mut bridge.media.book;
            book.sessions.insert(playing.clone(), session);
            book.pip_open.insert(by_hand.clone());
        }
        let steps = || app.pop_out_steps(&app.shown_state());
        let leave = || {
            app.dispatch_quietly(state::Action::NewTab {
                window: home.clone(),
                tab: state::actions::NewTab::default(),
            });
        };
        assert_eq!(steps(), [(playing.clone(), Step::Nothing)], "on screen");
        leave();
        assert_eq!(steps(), [(playing.clone(), Step::Nothing)], "away");

        let tab = playing.clone();
        app.dispatch_quietly(state::Action::ActivateTab { tab });
        app.bridge.lock().media.book.pip_open.remove(&by_hand);
        assert_eq!(steps(), [(playing.clone(), Step::Nothing)], "back");
        leave();
        assert_eq!(steps(), [(playing, Step::Open(1))], "none is open by hand");
    }

    #[test]
    fn a_second_video_still_pops_out_while_the_first_ones_pop_out_closes() {
        use crate::extension_windows::tests::{new_tab, settle, world_on};
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _engine, home) = world_on(true, engine::EngineBackend::Windows);
        let first = new_tab(&app, &home, "https://first.example/");
        let second = new_tab(&app, &home, "https://second.example/");
        settle(&app);
        {
            let mut bridge = app.bridge.lock();
            let media = &mut bridge.media;
            for tab in [&first, &second] {
                let now = playing_video();
                let session = ui::media::session::Session {
                    now,
                    played_at: 1.0,
                };
                media.book.sessions.insert(tab.clone(), session);
            }
            media.book.pip_open.insert(first.clone());
            media.pop_outs.ours.insert(first.clone(), Stage::Open);
        }
        let steps = || HashMap::from_iter(app.pop_out_steps(&app.shown_state()));
        let nothing = HashMap::from([
            (first.clone(), Step::Nothing),
            (second.clone(), Step::Nothing),
        ]);
        assert_eq!(steps(), nothing, "the second is on screen");

        let show = |tab: &TabId| {
            let tab = tab.clone();
            app.dispatch_quietly(state::Action::ActivateTab { tab });
        };
        show(&first);
        let asked = HashMap::from([(first, Step::Close), (second.clone(), Step::Open(1))]);
        assert_eq!(steps(), asked);
        assert_eq!(steps(), nothing, "the first is still closing");
        let now = app.clock_now();
        let mut bridge = app.bridge.lock();
        assert!(bridge.media.pop_outs.may_open(&second, 1, true, now));
    }

    #[test]
    fn a_video_left_again_while_its_pop_out_closes_pops_out_once_that_is_done() {
        let mut video = Watched::new();
        let asked = video.leave();
        assert!(video.may_open(asked, true));
        video.reported(true);
        assert_eq!(video.step(true, true, true), Step::Close);
        assert_eq!(video.step(true, true, true), Step::Nothing, "asked once");
        assert_eq!(video.step(false, true, true), Step::Nothing);
        video.reported(false);
        assert_eq!(video.step(false, true, false), Step::Open(2));
    }

    #[test]
    fn a_video_that_starts_on_screen_is_known_to_be_in_sight_at_once() {
        use crate::extension_windows::tests::{new_tab, settle, world_on};
        let _scope = crate::control_scope::ControlScope::isolated();
        let (app, _engine, home) = world_on(true, engine::EngineBackend::Windows);
        let video = new_tab(&app, &home, "https://video.example/");
        settle(&app);
        app.set_now_playing(&video, Some(playing_video()));
        settle(&app);
        let known = app.bridge.lock().media.pop_outs.in_sight.contains(&video);
        assert_eq!(known, APP_DECIDES_POP_OUTS);
    }

    #[test]
    fn only_a_change_of_the_program_in_front_asks_again() {
        let mut pops = PopOuts::default();
        let asked = [true, true, false, false, true].map(|front| pops.front_changed(front));
        assert_eq!(asked, [true, false, true, false, true]);
    }

    #[test]
    fn only_a_sites_own_block_counts() {
        let rule = |value: &str, default: bool| serde_json::json!({ "settings": { AUTO_PIP: { "value": value, "isDefault": default } } });
        assert!(blocked_on_site(&rule("block", false)));
        assert!(!blocked_on_site(&rule("block", true)));
        assert!(!blocked_on_site(&rule("allow", false)));
        assert!(!blocked_on_site(&serde_json::Value::Null));
    }
}
