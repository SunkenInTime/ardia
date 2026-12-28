use std::collections::{HashMap, HashSet};

use ardia_engine::{Services, TabCommand};
use ardia_state::{BrowserState, TabId, WindowId};
use ardia_ui::UiHost as _;
use ardia_ui::media::session::Playback;
use ardia_ui::site::model::AUTO_PIP;

use crate::coordinator::AppCoordinator;

const APP_DECIDES_POP_OUTS: bool = ardia_platform::OsKind::current().is_windows();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Opened {
    reported: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    Open,
    Close,
}

#[derive(Debug, Default)]
pub(crate) struct PopOuts {
    in_sight: HashSet<TabId>,
    opened: HashMap<TabId, Opened>,
    app_in_front: Option<bool>,
}

impl PopOuts {
    fn front_changed(&mut self, in_front: bool) -> bool {
        self.app_in_front.replace(in_front) != Some(in_front)
    }

    fn step(&mut self, tab: &TabId, seen: bool, wanted: bool, open: bool) -> Step {
        if seen {
            self.in_sight.insert(tab.clone());
            return match self.opened.remove(tab) {
                Some(_) if open => Step::Close,
                _ => Step::Nothing,
            };
        }
        if !self.in_sight.remove(tab) || !wanted || open {
            return Step::Nothing;
        }
        self.opened.insert(tab.clone(), Opened::default());
        Step::Open
    }

    pub(crate) fn reported(&mut self, tab: &TabId, active: bool) {
        if active {
            if let Some(opened) = self.opened.get_mut(tab) {
                opened.reported = true;
            }
        } else if self.opened.get(tab).is_some_and(|opened| opened.reported) {
            self.opened.remove(tab);
        }
    }

    fn still_wanted(&self, tab: &TabId) -> bool {
        self.opened.contains_key(tab)
    }

    fn keep_only(&mut self, live: impl Fn(&TabId) -> bool) {
        self.in_sight.retain(&live);
        self.opened.retain(|tab, _| live(tab));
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

    pub(crate) fn reconsider_pop_outs(&self) {
        if !APP_DECIDES_POP_OUTS || self.is_shutting_down() {
            return;
        }
        let state = self.shown_state();
        let steps = self.pop_out_steps(&state);
        for (tab, step) in steps {
            match step {
                Step::Nothing => {}
                Step::Open => self.pop_out(&state, tab),
                Step::Close => self.with_media_tab(&tab, TabCommand::ExitPictureInPicture),
            }
        }
    }

    fn pop_out_steps(&self, state: &BrowserState) -> Vec<(TabId, Step)> {
        let playing: Vec<(TabId, bool)> = {
            let bridge = self.bridge.lock();
            let book = &bridge.media.book;
            book.sessions
                .iter()
                .filter(|(tab, _)| !crate::webkit::page::has(tab))
                .map(|(tab, session)| {
                    let playing =
                        session.now.has_video && session.now.playback == Playback::Playing;
                    (tab.clone(), playing)
                })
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
        let mut bridge = self.bridge.lock();
        let media = &mut bridge.media;
        media
            .pop_outs
            .keep_only(|tab| sights.iter().any(|(listed, ..)| listed == tab));
        sights
            .into_iter()
            .map(|(tab, seen, wanted)| {
                let open = media.book.pip_open.contains(&tab);
                let step = media.pop_outs.step(&tab, seen, wanted, open);
                (tab, step)
            })
            .collect()
    }

    fn pop_out(&self, state: &BrowserState, tab: TabId) {
        let Some(listed) = state.tab(tab.as_str()) else {
            return;
        };
        let origin = ardia_webkit::site_settings::origin_of(&listed.url);
        let (Some(engine), Some(dir), Some(origin)) = (
            self.engine(),
            self.service_profile_dir(&listed.profile_id),
            origin,
        ) else {
            return;
        };
        let rules = Services::new(engine.as_ref(), &dir)
            .sites()
            .settings(&origin);
        let me = self.weak();
        self.spawn(async move {
            let blocked = rules.await.is_ok_and(|rules| blocked_on_site(&rules));
            let Some(me) = me.upgrade() else {
                return;
            };
            let wanted = me.bridge.lock().media.pop_outs.still_wanted(&tab);
            if blocked || !wanted {
                return;
            }
            me.send(ardia_ui::host::HostCommand::EnterPip(tab));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> TabId {
        TabId::from("video")
    }

    #[test]
    fn a_playing_video_pops_out_when_it_leaves_sight_and_goes_back_in_after() {
        let (mut pops, tab) = (PopOuts::default(), tab());
        assert_eq!(pops.step(&tab, true, true, false), Step::Nothing);
        assert_eq!(pops.step(&tab, false, true, false), Step::Open);
        assert_eq!(pops.step(&tab, false, true, false), Step::Nothing);
        pops.reported(&tab, true);
        assert_eq!(pops.step(&tab, false, true, true), Step::Nothing);
        assert_eq!(pops.step(&tab, true, true, true), Step::Close);
        pops.reported(&tab, false);
        assert_eq!(pops.step(&tab, true, true, false), Step::Nothing);
        assert_eq!(pops.step(&tab, false, true, false), Step::Open);
    }

    #[test]
    fn one_closed_while_away_stays_closed_until_its_tab_was_seen_again() {
        let (mut pops, tab) = (PopOuts::default(), tab());
        pops.step(&tab, true, true, false);
        assert_eq!(pops.step(&tab, false, true, false), Step::Open);
        pops.reported(&tab, true);
        pops.reported(&tab, false);
        assert!(!pops.still_wanted(&tab));
        assert_eq!(pops.step(&tab, false, true, false), Step::Nothing);
        pops.step(&tab, true, true, false);
        assert_eq!(pops.step(&tab, false, true, false), Step::Open);
    }

    #[test]
    fn what_was_not_playing_or_was_opened_by_hand_is_left_alone() {
        let (mut pops, tab) = (PopOuts::default(), tab());
        pops.step(&tab, true, false, false);
        assert_eq!(pops.step(&tab, false, false, false), Step::Nothing);
        assert_eq!(pops.step(&tab, false, true, false), Step::Nothing);
        pops.step(&tab, true, true, true);
        assert_eq!(pops.step(&tab, false, true, true), Step::Nothing);
        assert_eq!(pops.step(&tab, true, true, true), Step::Nothing);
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
