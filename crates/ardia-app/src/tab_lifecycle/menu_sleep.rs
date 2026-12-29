use std::collections::{BTreeMap, HashMap};

use ardia_state::TabId;
use ardia_state::model::Millis;
use ardia_state::tab_use::only_in_picture_in_picture;
use ardia_state::tabs::Tab;
use ardia_telemetry::Consent;

use super::engine_codes::DEVTOOLS_CLIENT_ATTACHED;
use super::{MENU_SLEEP_SETTLES_MS, kept_awake_reason, note_menu_sleep_kept_reason};
use crate::coordinator::AppCoordinator;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptAwake {
    PlayingOrSharing,
    Audio,
    PictureInPicture,
    Capturing,
    Device,
    DevTools,
    TypedInput,
    LiveConnection,
    NoPage,
    Other,
}

impl KeptAwake {
    pub fn field(self) -> &'static str {
        match self {
            Self::PlayingOrSharing => "playingOrSharing",
            Self::Audio => "audio",
            Self::PictureInPicture => "pictureInPicture",
            Self::Capturing => "capturing",
            Self::Device => "device",
            Self::DevTools => "devTools",
            Self::TypedInput => "typedInput",
            Self::LiveConnection => "liveConnection",
            Self::NoPage => "noPage",
            Self::Other => "other",
        }
    }

    pub fn wording(self, several: bool) -> Option<&'static str> {
        match self {
            Self::PlayingOrSharing => Some("something is playing or being shared"),
            Self::Audio => Some("sound is playing"),
            Self::PictureInPicture => Some("Picture in Picture is open"),
            Self::Capturing => Some("the camera, microphone or screen is in use"),
            Self::Device => Some("a Bluetooth or USB device is connected"),
            Self::DevTools => Some("Developer Tools are open"),
            Self::TypedInput if several => Some("you typed in them"),
            Self::TypedInput => Some("you typed in it"),
            Self::LiveConnection => Some("a live connection is open"),
            Self::NoPage | Self::Other => None,
        }
    }
}

#[derive(Debug)]
pub(super) struct MenuSleep {
    at: Millis,
    pub(super) consent: Option<Consent>,
    ask: u64,
    told: bool,
}

#[derive(Debug, Default)]
pub(crate) struct MenuSleeps {
    waiting: HashMap<TabId, MenuSleep>,
    kept: Vec<(u64, TabId, KeptAwake)>,
    asks: u64,
}

impl MenuSleeps {
    pub(crate) fn note(&mut self, tabs: &[TabId], at: Millis, consent: Option<Consent>) {
        self.retain(at, |_| true);
        self.asks += 1;
        for tab in tabs {
            let sleep = MenuSleep {
                at,
                consent: consent.clone(),
                ask: self.asks,
                told: false,
            };
            self.waiting.insert(tab.clone(), sleep);
        }
    }

    pub(super) fn retain(&mut self, now: Millis, listed: impl Fn(&TabId) -> bool) {
        self.waiting
            .retain(|tab, sleep| listed(tab) && now - sleep.at < MENU_SLEEP_SETTLES_MS);
    }

    pub(crate) fn forget(&mut self, tab: &TabId) {
        self.waiting.remove(tab);
    }

    pub(super) fn settle(
        &mut self,
        tab: &TabId,
        kept_by: Option<KeptAwake>,
        now: Millis,
    ) -> Option<MenuSleep> {
        self.retain(now, |_| true);
        let sleep = self.waiting.remove(tab)?;
        if let Some(reason) = kept_by.filter(|_| !sleep.told) {
            self.kept.push((sleep.ask, tab.clone(), reason));
        }
        Some(sleep)
    }

    fn take_kept(&mut self) -> BTreeMap<u64, Vec<(TabId, KeptAwake)>> {
        let mut asks: BTreeMap<u64, Vec<(TabId, KeptAwake)>> = BTreeMap::new();
        for (ask, tab, reason) in self.kept.drain(..) {
            asks.entry(ask).or_default().push((tab, reason));
        }
        for sleep in self.waiting.values_mut() {
            sleep.told |= asks.contains_key(&sleep.ask);
        }
        asks
    }
}

impl AppCoordinator {
    pub(crate) fn settle_menu_sleep(
        &self,
        tab: &TabId,
        kept_by: Option<KeptAwake>,
        past_automatic: bool,
    ) {
        let from_menu =
            self.bridge
                .lock()
                .lifecycle
                .menu_sleeps
                .settle(tab, kept_by, super::lifecycle_now());
        let Some(MenuSleep { consent, .. }) = from_menu else {
            return;
        };
        if let Some(reason) = kept_by {
            ardia_telemetry::counts::add_for(consent.as_ref(), "menu_sleeps_kept_awake", 1);
            note_menu_sleep_kept_reason(consent.as_ref(), reason.field());
        }
        if past_automatic {
            ardia_telemetry::counts::add_for(consent.as_ref(), "menu_sleeps_past_automatic", 1);
        }
    }

    pub(crate) fn why_in_use(&self, listed: &Tab) -> KeptAwake {
        let state = self.store().snapshot();
        let tab = state.tab(listed.id.as_str()).map_or(listed, |now| now);
        if only_in_picture_in_picture(&state, tab) {
            KeptAwake::PictureInPicture
        } else {
            KeptAwake::PlayingOrSharing
        }
    }

    pub(super) fn why_kept(&self, tab: &TabId, mut kept_by: Vec<i32>) -> KeptAwake {
        if !self.devtools_open(tab) {
            kept_by.retain(|code| *code != DEVTOOLS_CLIENT_ATTACHED);
        }
        kept_awake_reason(&kept_by)
    }

    pub(crate) fn tell_menu_sleeps_kept_awake(&self) {
        let asks = self.bridge.lock().lifecycle.menu_sleeps.take_kept();
        if asks.is_empty() {
            return;
        }
        let state = self.store().snapshot();
        for kept in asks.into_values() {
            let (first, reason) = &kept[0];
            let Some(tab) = state.tab(first.as_str()) else {
                continue;
            };
            let several = kept.len() > 1;
            let who = if several {
                format!("{} tabs", kept.len())
            } else {
                format!("“{}”", Self::tab_name(&state, first, tab))
            };
            let shared = kept.iter().all(|(_, other)| other == reason);
            let why = shared.then(|| reason.wording(several)).flatten();
            self.push_stayed_awake_toast(&tab.window_id, &who, why);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_refused_after_its_menu_action_was_told_adds_no_second_toast() {
        let [first, late] = ["first", "late"].map(TabId::new);
        let mut sleeps = MenuSleeps::default();
        sleeps.note(&[first.clone(), late.clone()], 0, None);
        sleeps.settle(&first, Some(KeptAwake::Audio), 1);
        assert_eq!(sleeps.take_kept().len(), 1);
        let asked = sleeps.settle(&late, Some(KeptAwake::Audio), 2);
        assert!(asked.is_some(), "it still counts as a menu sleep");
        assert!(sleeps.take_kept().is_empty());
        sleeps.note(std::slice::from_ref(&late), 3, None);
        sleeps.settle(&late, Some(KeptAwake::Audio), 4);
        assert_eq!(sleeps.take_kept().len(), 1, "a new action is told again");
        assert!(sleeps.settle(&late, Some(KeptAwake::Audio), 5).is_none());
        assert!(sleeps.take_kept().is_empty(), "nobody asked from a menu");
    }
}
