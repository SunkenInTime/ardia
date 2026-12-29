use ardia_engine::{BrowserEngine, EXTENSION_ACTIVATION, EngineTabId, EngineWindowId, TabInfo};
use ardia_state::actions::Action;
use ardia_state::windows::WindowKind;
use ardia_state::{BrowserState, TabId, WindowId};
use ardia_ui::UiHost;

use crate::coordinator::{AppCoordinator, LeaveState, ShellEffect};

impl AppCoordinator {
    pub(super) fn cli_blank_insert(
        &self,
        engine: &dyn BrowserEngine,
        window: &WindowId,
        info: &TabInfo,
        opener: Option<EngineTabId>,
        disposition: &str,
    ) -> bool {
        if !super::is_blank_link(&info.url) || info.tab_id <= 0 || !self.program_control_on() {
            return false;
        }
        let inferred = match disposition {
            "foreground_tab" | "foreground" => self
                .store
                .snapshot()
                .active_tab(window.as_str())
                .is_some_and(|tab| crate::new_tab_pages::shows_bare_new_tab(tab)),
            _ => super::opened_behind(disposition) && opener.is_some(),
        };
        if !inferred {
            return false;
        }
        let args = serde_json::json!({ "tab": info.tab_id });
        let mut reply = engine.call_service("ac_cli_owns_tab", "", &args.to_string());
        matches!(reply.try_take(), Some(Ok(owner)) if owner["owned"] == true && owner["shown"] == false)
    }

    pub(super) fn on_tab_activated(&self, engine_window: EngineWindowId, tab: EngineTabId) {
        let Some(window) = self.state_window(engine_window) else {
            return;
        };
        let now = self.clock_now();
        let state = self.store.snapshot();
        let chosen = self.state_tab(tab);
        let in_hidden_profile_strip = chosen.as_ref().is_some_and(|chosen| {
            state.window(window.as_str()).is_some_and(|w| {
                state.tab(chosen.as_str()).is_some_and(|t| {
                    crate::reconcile::canonical_profile_folder(&state, &t.profile_id)
                        != crate::reconcile::canonical_profile_folder(&state, &w.profile_id)
                })
            })
        });
        if in_hidden_profile_strip {
            let mut bridge = self.bridge.lock();
            let _ = bridge.strip_follow.take_inserted(tab, now);
            let _ = bridge.strip_follow.is_echo(&window, tab, now);
            return;
        }
        let (chosen, left_closed, trigger) = {
            let mut bridge = self.bridge.lock();
            let previous = bridge.engine_active.insert(window.clone(), tab);
            if previous != Some(tab) {
                self.require_reconcile();
            }
            let inserted = bridge.strip_follow.take_inserted(tab, now);
            if bridge.strip_follow.is_echo(&window, tab, now) || previous == Some(tab) {
                return;
            }
            let Some(previous) = previous else {
                return;
            };
            let left_closed = bridge.strip_follow.awaiting_echo(&window, now)
                || bridge.strip_follow.closing_shown(&window, now)
                || bridge.deferred_activate.contains_key(&window)
                || bridge.closing_tabs.contains(&previous)
                || bridge.tabs.by_right(&previous).is_none();
            let trigger = if inserted {
                crate::strip_follow::Trigger::Insert
            } else {
                crate::strip_follow::Trigger::Activate
            };
            (bridge.tabs.by_right(&tab).cloned(), left_closed, trigger)
        };
        let shown = state.active_tab(window.as_str()).map(|t| t.id.clone());
        let follows = chosen.as_ref().filter(|chosen| {
            !left_closed
                && shown.as_ref() != Some(*chosen)
                && state.window(window.as_str()).is_some_and(|w| {
                    state.tab(chosen.as_str()).is_some_and(|t| {
                        t.window_id == w.id && t.profile_id == w.profile_id && !t.live.peek
                    })
                })
        });
        let Some(chosen) = follows.cloned() else {
            if left_closed || chosen.is_none() {
                self.touch(window);
                self.mark_dirty();
            }
            return;
        };
        if let Some(from) = shown {
            let (judged, keep_click) = {
                let mut bridge = self.bridge.lock();
                let open = bridge.media.pip_kinds.contains_key(&chosen);
                let judged =
                    bridge
                        .strip_follow
                        .judge(&window, &from, &chosen, now, trigger, |_| open);
                let keep_click = !open
                    && bridge
                        .strip_follow
                        .undoes_click(&window, &from, &chosen, now);
                (judged, keep_click)
            };
            if let Some(bounce) = judged {
                bounce.count();
                let judged = bounce.judged;
                log::warn!(
                    "Chromium's tab strip selected {} right after a switch ({judged:?})",
                    if matches!(judged, crate::strip_follow::Judged::Elsewhere) {
                        "another tab"
                    } else {
                        "the tab the user had just left"
                    }
                );
            }
            if keep_click
                && !state
                    .split_of(from.as_str())
                    .is_some_and(|split| split.contains(chosen.as_str()))
            {
                self.touch(window);
                self.mark_dirty();
                return;
            }
        }
        self.dispatch_quietly(Action::ActivateTab { tab: chosen });
        self.mark_dirty();
    }

    pub(super) fn on_activation_requested(&self, engine_tab: EngineTabId, reason: &str) {
        if reason != EXTENSION_ACTIVATION {
            let mut bridge = self.bridge.lock();
            if bridge.leave_states.get(&engine_tab) == Some(&LeaveState::Asking) {
                bridge
                    .leave_states
                    .insert(engine_tab, LeaveState::Prompting);
            }
            if let Some(question) = bridge.open_questions.get_mut(&engine_tab) {
                question.shown = true;
            }
        }
        let Some(tab) = self.state_tab(engine_tab) else {
            return;
        };
        let window = self.window_of(&tab);
        let switches = window.as_ref().is_some_and(|window| {
            self.store.read(|state| {
                state
                    .active_tab(window.as_str())
                    .is_none_or(|active| active.id != tab)
            })
        });
        if reason == "page" && switches {
            ardia_telemetry::counts::count("engine_page_activations");
        }
        self.dispatch_quietly(Action::ActivateTab { tab });
        if reason == EXTENSION_ACTIVATION {
            ardia_telemetry::counts::count("extension_tab_activations");
        } else if let Some(window) = window {
            if !self.store.read(|state| focused_already(state, &window)) {
                self.dispatch_quietly(Action::FocusWindow {
                    window: window.clone(),
                });
            }
            self.effect(ShellEffect::FocusWindow { window });
        }
    }

    pub(super) fn select_pressed_half(&self, window: &WindowId, tab: TabId) {
        let other_half_shown = self.store.read(|state| {
            state.shown_peek(window.as_str()).is_none()
                && state.active_tab(window.as_str()).is_some_and(|active| {
                    active.id != tab
                        && state
                            .split_of(active.id.as_str())
                            .is_some_and(|split| split.contains(tab.as_str()))
                })
        });
        if !other_half_shown || self.agent_just_pressed(&tab) {
            return;
        }
        self.dispatch(Action::ActivateTab { tab });
    }
}

fn focused_already(state: &BrowserState, window: &WindowId) -> bool {
    state.focus_order.first() == Some(window)
        && state.window(window.as_str()).is_some_and(|listed| {
            listed.kind != WindowKind::Main
                || listed.profile_id.is_incognito()
                || state.last_profile_id.as_ref() == Some(&listed.profile_id)
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ardia_engine::mock::MockCall;
    use ardia_engine::{BrowserEngine, EngineEvent, MockBrowserEngine, WindowCommand};
    use ardia_state::NewTab;
    use ardia_state::ids::IdGen;

    use super::*;

    type World = (Arc<AppCoordinator>, Arc<MockBrowserEngine>, WindowId);

    fn open(app: &AppCoordinator, window: &WindowId) -> TabId {
        let (window, tab) = (window.clone(), NewTab::default());
        let opened = app.dispatch_action(Action::NewTab { window, tab }).unwrap();
        opened.tab.unwrap()
    }

    fn split_with_the_right_half_selected(launch: &str) -> (World, [TabId; 2]) {
        let store = crate::test_fixtures::fresh_store(IdGen::with_launch(launch));
        let engine = Arc::new(MockBrowserEngine::started());
        let dyn_engine: Arc<dyn BrowserEngine> = engine.clone();
        let app = AppCoordinator::new(Arc::new(store), dyn_engine, Default::default());
        app.start();
        app.pump();
        let window = app.focused_window().unwrap();
        let tabs = [open(&app, &window), open(&app, &window)];
        app.dispatch_action(Action::SplitTabs {
            tabs: tabs.to_vec(),
            orientation: ardia_state::model::Orientation::Horizontal,
        })
        .unwrap();
        select(&app, &tabs[1]);
        ((app, engine, window), tabs)
    }

    fn select(app: &AppCoordinator, tab: &TabId) {
        app.dispatch_action(Action::ActivateTab { tab: tab.clone() })
            .unwrap();
        app.pump();
    }

    fn active_after_press(world: &World, tab: &TabId) -> TabId {
        active_after(world, tab, serde_json::json!({}))
    }

    fn active_after((app, engine, window): &World, tab: &TabId, data: serde_json::Value) -> TabId {
        let engine_tab = app.engine_tab(tab).unwrap().get();
        let payload = serde_json::json!({ "tab": engine_tab, "data": data });
        engine.emit(EngineEvent::Service(ardia_engine::ServiceEvent {
            topic: "tab.pagePress".into(),
            profile: None,
            off_the_record: false,
            payload,
        }));
        app.pump();
        app.pump();
        let state = app.store().snapshot();
        state.active_tab(window.as_str()).unwrap().id.clone()
    }

    #[test]
    fn a_press_in_the_other_half_selects_it_once_and_stays() {
        let (world, [left, _]) = split_with_the_right_half_selected("press-half");
        let (app, engine, _) = &world;
        engine.take_calls();
        assert_eq!(active_after_press(&world, &left), left);

        let revision = app.store().current().0;
        assert_eq!(active_after_press(&world, &left), left);
        assert_eq!(app.store().current().0, revision);
        let calls = engine.take_calls();
        let activations = calls
            .iter()
            .filter(|call| matches!(call, MockCall::Window(_, WindowCommand::ActivateTab { .. })));
        assert_eq!(activations.count(), 1);
    }

    #[test]
    fn a_press_outside_the_shown_halves_or_behind_a_peek_selects_nothing() {
        let (world, [left, right]) = split_with_the_right_half_selected("press-hidden");
        let (app, _, window) = &world;
        let other = open(app, window);
        assert_eq!(active_after_press(&world, &left), other);
        select(app, &right);
        assert_eq!(active_after_press(&world, &other), right);

        app.dispatch_action(Action::OpenPeek {
            window: window.clone(),
            url: "https://peek.example/".into(),
            source: Some(right.clone()),
        })
        .unwrap();
        app.pump();
        assert_eq!(active_after_press(&world, &left), right);
    }

    #[test]
    fn a_key_in_the_page_only_folds_the_handoff_card() {
        let (world, [left, right]) = split_with_the_right_half_selected("press-key");
        let (app, _, window) = &world;
        let (reply, _answer) = futures::channel::oneshot::channel();
        let id = crate::handoff::next_id();
        let card = ardia_ui::window::page_overlays::HandoffCard {
            id: id.clone(),
            site: crate::handoff::site_of("https://bank.example/login"),
            reason: "Solve the CAPTCHA".into(),
            hint: None,
            collapsed: false,
        };
        let pending = crate::handoff::Pending {
            id,
            connection: 1,
            card,
            reply,
        };
        app.begin_handoff(left.clone(), pending).unwrap();
        let key = serde_json::json!({ "key": true });
        assert_eq!(active_after(&world, &left, key), right);
        assert!(app.handoff_card(&left).is_some_and(|card| card.collapsed));
        assert!(!app.bridge.lock().page_presses.contains(window));
        assert_eq!(active_after_press(&world, &left), left);
        assert!(app.bridge.lock().page_presses.contains(window));
    }

    #[test]
    fn an_agents_own_press_never_moves_the_persons_selection() {
        let (world, [left, right]) = split_with_the_right_half_selected("press-agent");
        let app = &world.0;
        let start = std::time::Instant::now();
        app.set_clock(move || start);
        let stamp = app.note_agent_input(7, left.clone());
        app.land_agent_input(7, left.clone(), stamp, None);
        assert_eq!(active_after_press(&world, &left), right);
        app.set_clock(move || start + crate::handoff::AGENT_ECHO);
        assert_eq!(active_after_press(&world, &left), left);
    }
}
