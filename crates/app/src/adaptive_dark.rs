use std::sync::Arc;

use engine::{BrowserEngine, EngineError};
use serde_json::json;
use state::BrowserState;
use state::sync_engine::IndexMap;

use crate::coordinator::AppCoordinator;

pub const SET_CALL: &str = "ac_adaptive_dark_set";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub dark: bool,
    pub everywhere: bool,
    pub sites: IndexMap<String, bool>,
}

impl Plan {
    pub fn of(state: &BrowserState, system_dark: bool) -> Plan {
        Plan {
            dark: state.app_dark(system_dark),
            everywhere: state.settings.adaptive_dark_mode,
            sites: state.settings.adaptive_dark_mode_sites.clone(),
        }
    }

    pub fn never_adapts(&self) -> bool {
        !self.everywhere && !self.sites.values().any(|on| *on)
    }

    pub fn args(&self) -> String {
        json!({
            "dark": self.dark,
            "everywhere": self.everywhere,
            "sites": self.sites,
        })
        .to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatch {
    Skip,
    Call,
}

pub fn send_for(previous: Option<&Plan>, next: &Plan) -> Dispatch {
    match previous {
        Some(sent) if sent == next => Dispatch::Skip,
        None if next.never_adapts() => Dispatch::Skip,
        _ => Dispatch::Call,
    }
}

pub fn toggle_counter(sent: &Plan, next: &Plan) -> Option<&'static str> {
    match (sent.everywhere, next.everywhere) {
        (false, true) => Some("adaptive_dark_mode_turned_on"),
        (true, false) => Some("adaptive_dark_mode_turned_off"),
        _ => None,
    }
}

pub fn reply_counter(outcome: &Result<serde_json::Value, EngineError>) -> Option<&'static str> {
    match outcome {
        Ok(_) => None,
        Err(EngineError::MissingService(_) | EngineError::Unsupported(_)) => {
            Some("adaptive_dark_mode_engine_missing")
        }
        Err(_) => Some("adaptive_dark_mode_engine_failures"),
    }
}

impl AppCoordinator {
    pub(crate) fn apply_adaptive_dark(
        &self,
        state: &BrowserState,
        engine: &Arc<dyn BrowserEngine>,
    ) {
        if !engine.is_started() {
            return;
        }
        let plan = Plan::of(state, self.system_dark());
        let toggled = {
            let mut bridge = self.bridge.lock();
            if send_for(bridge.adaptive_dark_sent.as_ref(), &plan) == Dispatch::Skip {
                bridge.adaptive_dark_sent.get_or_insert(plan);
                return;
            }
            bridge
                .adaptive_dark_sent
                .replace(plan.clone())
                .and_then(|sent| toggle_counter(&sent, &plan))
        };
        if let Some(counter) = toggled {
            telemetry::counts::count(counter);
        }
        let reply = engine.call_service(SET_CALL, "", &plan.args());
        self.spawn(async move {
            let outcome = reply.await;
            match &outcome {
                Ok(answer) => log::debug!("Adaptive Dark Mode applied: {answer}"),
                Err(problem) => log::debug!("Adaptive Dark Mode didn't apply: {problem}"),
            }
            if let Some(counter) = reply_counter(&outcome) {
                telemetry::counts::count(counter);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use state::settings::{Appearance, Settings};

    #[allow(clippy::field_reassign_with_default)]
    fn state(appearance: Appearance, everywhere: bool, sites: &[(&str, bool)]) -> BrowserState {
        let mut state = BrowserState::default();
        state.settings = Settings {
            appearance,
            adaptive_dark_mode: everywhere,
            adaptive_dark_mode_sites: sites.iter().map(|(s, on)| ((*s).to_owned(), *on)).collect(),
            ..Settings::default()
        }
        .into();
        state
    }

    #[test]
    fn the_plan_follows_the_app_appearance_not_only_the_system() {
        let dark = Plan::of(&state(Appearance::Dark, true, &[]), false);
        assert!(dark.dark && dark.everywhere);
        let light = Plan::of(&state(Appearance::Light, true, &[]), true);
        assert!(!light.dark);
        let auto = Plan::of(&state(Appearance::Auto, true, &[]), true);
        assert!(auto.dark);
    }

    #[test]
    fn an_untouched_install_never_calls_the_engine() {
        let plan = Plan::of(&state(Appearance::Dark, false, &[]), true);
        assert_eq!(send_for(None, &plan), Dispatch::Skip);
        let off_only = Plan::of(
            &state(Appearance::Dark, false, &[("a.example", false)]),
            true,
        );
        assert_eq!(send_for(None, &off_only), Dispatch::Skip);
        let on = Plan::of(&state(Appearance::Dark, true, &[]), true);
        assert_eq!(send_for(None, &on), Dispatch::Call);
        assert_eq!(send_for(Some(&on), &on), Dispatch::Skip);
        assert_eq!(send_for(Some(&on), &plan), Dispatch::Call);
    }

    #[test]
    fn the_args_carry_no_more_than_the_choices() {
        let plan = Plan::of(
            &state(Appearance::Dark, false, &[("a.example", true)]),
            true,
        );
        let args: serde_json::Value = serde_json::from_str(&plan.args()).unwrap();
        assert_eq!(
            args,
            json!({"dark": true, "everywhere": false, "sites": {"a.example": true}})
        );
    }

    #[test]
    fn turning_it_on_and_off_is_counted_once_each() {
        let off = Plan::of(&state(Appearance::Dark, false, &[]), true);
        let on = Plan::of(&state(Appearance::Dark, true, &[]), true);
        assert_eq!(
            toggle_counter(&off, &on),
            Some("adaptive_dark_mode_turned_on")
        );
        assert_eq!(
            toggle_counter(&on, &off),
            Some("adaptive_dark_mode_turned_off")
        );
        let light_on = Plan::of(&state(Appearance::Light, true, &[]), true);
        assert_eq!(toggle_counter(&on, &light_on), None);
    }

    #[test]
    fn an_older_engine_is_counted_not_failed() {
        assert_eq!(
            reply_counter(&Err(EngineError::MissingService(SET_CALL.into()))),
            Some("adaptive_dark_mode_engine_missing")
        );
        assert_eq!(reply_counter(&Ok(json!({"adapted": 1}))), None);
    }
}
