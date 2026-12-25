use ardia_engine::{EngineTabId, EngineWindowId, PopupBounds, TabInfo};
use ardia_platform::LogicalRect;
use ardia_state::actions::{Action, PageUpdate};
use ardia_state::model::Frame;
use ardia_state::windows::WindowKind;
use ardia_theme::layout::{
    LITTLE_ARDIA_BAR_HEIGHT, LITTLE_ARDIA_DEFAULT_SIZE, LITTLE_ARDIA_MIN_SIZE,
};

use crate::coordinator::AppCoordinator;

pub(crate) fn popup_frame(asked: PopupBounds, home: LogicalRect, inset: f32) -> Frame {
    let side = |asked: Option<f64>, axis: usize, around: f32| {
        let usable = asked.filter(|side| side.is_finite() && *side > 0.0);
        usable
            .map_or(f64::from(LITTLE_ARDIA_DEFAULT_SIZE[axis]), |side| {
                side + f64::from(around)
            })
            .max(f64::from(LITTLE_ARDIA_MIN_SIZE[axis]))
    };
    let width = side(asked.width, 0, 2.0 * inset);
    let height = side(asked.height, 1, LITTLE_ARDIA_BAR_HEIGHT + inset);
    let place = |asked: Option<f64>, start: f64, room: f64, own: f64| {
        asked
            .filter(|at| at.is_finite())
            .unwrap_or_else(|| start + ((room - own) / 2.0).max(0.0))
            .round()
    };
    Frame::new(
        place(asked.x, home.x, home.width, width),
        place(asked.y, home.y, home.height, height),
        width,
        height,
    )
}

impl AppCoordinator {
    pub(crate) fn opens_page_popup(
        &self,
        tab: EngineTabId,
        home: EngineWindowId,
        opener: Option<EngineTabId>,
        info: &TabInfo,
    ) -> bool {
        let asked = self.bridge.lock().popup_offers.remove(&tab);
        let (Some(asked), Some(home_window)) = (asked, self.state_window(home)) else {
            return false;
        };
        let state = self.store().snapshot();
        let regular = state
            .window(home_window.as_str())
            .is_some_and(|window| window.kind != WindowKind::Incognito);
        if !regular {
            return false;
        }
        let opener = opener.and_then(|opener| self.state_tab(opener));
        let profile = opener
            .as_ref()
            .and_then(|opener| state.tab(opener.as_str()))
            .map(|opener| opener.profile_id.clone())
            .or_else(|| {
                let known = self.profile_owner(info.profile?)?;
                (!known.owner.is_private()).then(|| known.owner.original().clone())
            });
        let around = crate::host_window::geometry(self, &home_window)
            .map(|geometry| geometry.frame)
            .unwrap_or_default();
        let opened = self.store().dispatch(Action::OpenWindow {
            kind: WindowKind::LittleArdia,
            profile,
            url: None,
            frame: Some(popup_frame(
                asked,
                around,
                state.settings.page_frame_inset(false, false),
            )),
        });
        let Some((popup, Some(placeholder))) = opened
            .ok()
            .and_then(|outcome| outcome.window.map(|window| (window, outcome.tab)))
        else {
            return false;
        };
        self.give_opener_container(&placeholder, opener.as_ref());
        {
            let mut bridge = self.bridge.lock();
            bridge
                .placeholders
                .insert(popup.clone(), placeholder.clone());
            bridge.strays.insert(popup, tab);
        }
        if !info.url.is_empty() {
            self.dispatch_quietly(Action::UpdatePage {
                tab: placeholder.clone(),
                update: PageUpdate {
                    url: Some(info.url.clone()),
                    title: (!info.title.is_empty()).then(|| info.title.clone()),
                    ..PageUpdate::default()
                },
            });
        }
        self.note_page_made_tab(&placeholder, ardia_state::model::PageEngine::Chromium);
        ardia_telemetry::counts::count("popup_windows_opened");
        self.mark_dirty();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(x: Option<f64>, y: Option<f64>, size: Option<[f64; 2]>) -> PopupBounds {
        PopupBounds {
            x,
            y,
            width: size.map(|size| size[0]),
            height: size.map(|size| size[1]),
        }
    }

    #[test]
    fn a_popup_gets_the_room_its_page_asked_for_below_the_bar() {
        let home = LogicalRect::new(100.0, 50.0, 1200.0, 800.0);
        let bar = f64::from(LITTLE_ARDIA_BAR_HEIGHT);
        let placed = popup_frame(
            asked(Some(30.0), Some(40.0), Some([500.0, 600.0])),
            home,
            9.0,
        );
        assert_eq!(placed, Frame::new(30.0, 40.0, 518.0, 609.0 + bar));
        let centered = popup_frame(asked(None, None, Some([500.0, 600.0])), home, 9.0);
        assert_eq!(centered, Frame::new(441.0, 127.0, 518.0, 609.0 + bar));
    }

    #[test]
    fn a_popup_never_opens_too_small_to_use() {
        let home = LogicalRect::new(0.0, 0.0, 400.0, 200.0);
        let [width, height] = LITTLE_ARDIA_MIN_SIZE.map(f64::from);
        for size in [[1.0, 1.0], [f64::NAN, -4.0]] {
            let frame = popup_frame(asked(None, None, Some(size)), home, 9.0);
            assert!(frame.width >= width && frame.height >= height);
            assert_eq!([frame.x, frame.y], [0.0, 0.0]);
        }
        let [width, height] = LITTLE_ARDIA_DEFAULT_SIZE.map(f64::from);
        let unsized_popup = popup_frame(asked(None, None, None), home, 9.0);
        assert_eq!([unsized_popup.width, unsized_popup.height], [width, height]);
    }
}
