use std::sync::Arc;

use state::TabId;

use super::{Held, set_volume, update};
use crate::host::UiHost;
use crate::media::session::{keyed_volume, shown_volume};

pub(super) fn silent(host: &Arc<dyn UiHost>, tab: &TabId) -> bool {
    let state = host.store().snapshot();
    state
        .tab(tab.as_str())
        .is_some_and(|t| state::mute::silenced(&state, t))
}

fn raises(key: &str) -> bool {
    matches!(key, "right" | "up" | "pageup")
}

fn unsilence(host: &Arc<dyn UiHost>, tab: &TabId) {
    let state = host.store().snapshot();
    let Some(listed) = state.tab(tab.as_str()) else {
        return;
    };
    for action in state::mute::set_silenced(&state, listed, false) {
        host.dispatch(action);
    }
}

#[derive(Clone)]
pub(super) struct KeyHandler {
    pub(super) host: Arc<dyn UiHost>,
    pub(super) key: String,
    pub(super) tab: TabId,
}

impl KeyHandler {
    pub(super) fn press(&self, key: &str) -> bool {
        let pressed = self.pressed(key).is_some();
        if pressed {
            self.held(Held::keyed);
        }
        pressed
    }

    pub(super) fn step(&self, key: &str) -> bool {
        let level = self.pressed(key);
        if let Some(level) = level {
            self.asked(level);
        }
        level.is_some()
    }

    pub(super) fn set(&self, level: f64) {
        self.send(level);
        self.asked(level);
    }

    fn pressed(&self, key: &str) -> Option<f64> {
        let silenced = silent(&self.host, &self.tab);
        if silenced && raises(key) {
            unsilence(&self.host, &self.tab);
            telemetry::counts::count("sidebar_player_volume_changes");
            return Some(shown_volume(self.page_volume(), false));
        }
        let level = keyed_volume(shown_volume(self.page_volume(), silenced), key)?;
        self.send(level);
        Some(level)
    }

    fn page_volume(&self) -> Option<f64> {
        self.host
            .media_session(&self.tab)
            .and_then(|session| session.now.volume)
    }

    fn send(&self, level: f64) {
        set_volume(&self.host, &self.tab, level, true, None);
        telemetry::counts::count("sidebar_player_volume_changes");
    }

    fn asked(&self, level: f64) {
        self.held(|held| {
            let frame = self.host.media_session(&self.tab).map(|s| s.now.frame);
            held.asked(level, frame);
        });
    }

    fn held(&self, change: impl FnOnce(&mut Held)) {
        update(&self.key, |state| {
            if state.tab.as_ref() == Some(&self.tab)
                && let Some(held) = &mut state.drag
            {
                change(held);
            }
        });
    }
}
