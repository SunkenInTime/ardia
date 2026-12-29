use super::*;

pub(super) fn shoot_the_handoff_card() {
    for dark in [false, true] {
        let look = if dark { "dark" } else { "light" };
        let mut shot = Shot::open(|host, _| {
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new().set("appearance", look),
                from_sync: false,
            });
        });
        let tab = shot
            .host
            .store()
            .snapshot()
            .active_tab(shot.window.as_str())
            .map(|tab| tab.id.clone())
            .expect("an active tab");
        shot.save(&format!("handoff-before-{look}"), 0, 2000);
        shot.host.set_page_overlay(
            tab.clone(),
            ui::window::page_overlays::PageOverlay {
                handoff: Some(ui::window::page_overlays::HandoffCard {
                    id: "shot".into(),
                    site: "example.com".into(),
                    reason: "Solve the CAPTCHA to continue".into(),
                    hint: Some("when your account opens".into()),
                    collapsed: false,
                }),
                ..Default::default()
            },
        );
        shot.settle();
        shot.save(&format!("handoff-card-{look}"), 0, 2000);
        shot.host
            .set_page_overlay(tab, ui::window::page_overlays::PageOverlay::default());
        shot.settle();
        shot.save(&format!("handoff-after-{look}"), 0, 2000);
    }
}

pub(super) fn shoot_the_handoff_pill() {
    for dark in [false, true] {
        let look = if dark { "dark" } else { "light" };
        let mut shot = Shot::open(|host, _| {
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new().set("appearance", look),
                from_sync: false,
            });
        });
        let tab = shot
            .host
            .store()
            .snapshot()
            .active_tab(shot.window.as_str())
            .map(|tab| tab.id.clone())
            .expect("an active tab");
        shot.host.set_page_overlay(
            tab,
            ui::window::page_overlays::PageOverlay {
                handoff: Some(ui::window::page_overlays::HandoffCard {
                    id: "shot".into(),
                    site: "example.com".into(),
                    reason: "Solve the CAPTCHA to continue".into(),
                    hint: Some("when your account opens".into()),
                    collapsed: true,
                }),
                ..Default::default()
            },
        );
        shot.settle();
        shot.save(&format!("handoff-pill-{look}"), 0, 2000);
    }
}

pub(super) fn shoot_the_agent_mark() {
    for dark in [false, true] {
        let look = if dark { "dark" } else { "light" };
        let mut shot = Shot::open(|host, _| {
            host.dispatch(Action::UpdateSettings {
                patch: SettingsPatch::new().set("appearance", look),
                from_sync: false,
            });
        });
        let tab = shot
            .host
            .store()
            .snapshot()
            .active_tab(shot.window.as_str())
            .map(|tab| tab.id.clone())
            .expect("an active tab");
        shot.host.set_agent_holds(tab.clone(), true);
        shot.host.set_page_overlay(
            tab,
            ui::window::page_overlays::PageOverlay {
                agent: true,
                cursor: Some((220, 140)),
                ..Default::default()
            },
        );
        shot.settle();
        shot.save(&format!("agent-mark-{look}"), 0, 2000);
    }
}
