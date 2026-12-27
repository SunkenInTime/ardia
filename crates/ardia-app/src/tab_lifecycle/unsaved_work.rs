use ardia_engine::EngineError;
use ardia_state::TabId;
use ardia_state::pin_share::live_page_of;

use super::engine_codes::{may_hold_unsaved_work, page_went_unchecked};
use super::is_awake_engine_tab;
use crate::coordinator::AppCoordinator;

const LONGER_THAN_ANY_TAB_IS_HIDDEN_SECONDS: f64 = 10.0 * 365.0 * 24.0 * 60.0 * 60.0;

impl AppCoordinator {
    pub(crate) fn without_unsaved_work(&self, mut tabs: Vec<TabId>) -> Vec<TabId> {
        let state = self.store().snapshot();
        tabs.retain(|tab| self.webkit_page_holds(&live_page_of(&state, tab)).is_none());
        let Some(engine) = self.engine().filter(|engine| engine.is_started()) else {
            return tabs;
        };
        tabs.retain(|tab| {
            let page = live_page_of(&state, tab);
            let engine_tab = {
                let bridge = self.bridge.lock();
                let Some(id) = bridge.tabs.by_left(&page) else {
                    return true;
                };
                if !is_awake_engine_tab(&bridge, &state, &page) {
                    return true;
                }
                *id
            };
            let answer = engine.sleep_if_hidden(engine_tab, LONGER_THAN_ANY_TAB_IS_HIDDEN_SECONDS);
            let safe = match answer {
                Ok(kept_by) if may_hold_unsaved_work(&kept_by) => Ok(false),
                Ok(kept_by) if page_went_unchecked(&kept_by) => {
                    engine.tab_info(engine_tab).map(|info| info.discarded)
                }
                answer => answer.map(|_| true),
            };
            match safe {
                Ok(safe) => safe,
                Err(EngineError::UnknownTab(_)) => true,
                Err(problem) => {
                    log::debug!("{tab} isn't cleaned up, its page couldn't be checked: {problem}");
                    false
                }
            }
        });
        tabs
    }
}

#[cfg(test)]
mod tests {
    use ardia_state::model::PageKind;
    use ardia_state::settings::SettingsPatch;
    use ardia_state::tab_share::family_key;
    use ardia_state::windows::WindowKind;
    use ardia_state::{Action, TabId};

    use crate::tab_lifecycle::tests::World;

    #[test]
    fn a_page_the_engine_could_not_check_is_kept() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(2);
        let [unchecked, ordinary] = [&world.hidden[0], &world.hidden[1]];
        for (tab, code) in [(unchecked, -1), (ordinary, 7)] {
            world
                .engine
                .set_soft_keeps(world.engine_tab(tab), vec![code]);
        }
        assert_eq!(
            world.app.without_unsaved_work(world.hidden.clone()),
            vec![ordinary.clone()]
        );
    }

    #[test]
    fn a_frozen_copy_of_a_shared_tab_asks_the_tab_that_has_the_page() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(1);
        let store = world.app.store();
        let holder = world.hidden[0].clone();
        world.app.dispatch_quietly(Action::UpdateSettings {
            patch: SettingsPatch::new().set("shareTabsAcrossWindows", true),
            from_sync: false,
        });
        world.app.dispatch_quietly(Action::OpenWindow {
            kind: WindowKind::Main,
            profile: None,
            url: None,
            frame: None,
        });
        world.pump();
        let copy_of = |tab: &TabId| -> TabId {
            let state = store.snapshot();
            let family = family_key(&state.tabs[tab]);
            state
                .tabs
                .values()
                .find(|other| other.id != *tab && family_key(other) == family)
                .map(|other| other.id.clone())
                .expect("the other window lists it too")
        };
        let copy = copy_of(&holder);
        for tab in [copy.clone(), copy_of(&world.front)] {
            world.app.dispatch_quietly(Action::ActivateTab { tab });
            world.pump();
        }
        assert_eq!(
            store.snapshot().tabs[&copy].page.kind,
            PageKind::Frozen {
                holder: holder.clone()
            }
        );
        assert!(world.app.engine_tab(&copy).is_none());
        for (codes, closes) in [(vec![7, 26], false), (vec![100, 7], false), (vec![7], true)] {
            world
                .engine
                .set_soft_keeps(world.engine_tab(&holder), codes.clone());
            for tab in [&copy, &holder] {
                let left = world.app.without_unsaved_work(vec![tab.clone()]);
                let expected = if closes {
                    vec![tab.clone()]
                } else {
                    Vec::new()
                };
                assert_eq!(left, expected, "{codes:?}");
            }
        }
    }
}
