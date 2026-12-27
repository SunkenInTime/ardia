use ardia_state::TabId;
use ardia_state::actions::Action;

use super::{Gated, Opening, OpeningAsk, passing_gate};
use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(super) fn gate_navigate(&self, tab: TabId, input: String) -> Gated {
        let state = self.store().snapshot();
        let Some(listed) = state.tab(tab.as_str()) else {
            return Gated::Proceed(Box::new(Action::Navigate { tab, input }));
        };
        let url = ardia_state::omnibox::url::resolve_input(
            &input,
            &state.default_search_engine(&listed.profile_id).url,
        );
        let asked = url.clone();
        let ask = OpeningAsk {
            url,
            via: "typed",
            window: Some(listed.window_id.clone()),
            tab: Some(tab.clone()),
            profile: Some(listed.profile_id.clone()),
        };
        let later_tab = tab.clone();
        let later_input = input.clone();
        let settled = self.decide_now_or_later(ask, move |me, verdict| {
            let state = me.store().snapshot();
            let Some(listed) = state.tab(later_tab.as_str()) else {
                return;
            };
            let (input, still_answered) = match verdict {
                Some(Opening::Cancel) => return,
                Some(Opening::Url(target)) => (target, true),
                None => {
                    let engine = state.default_search_engine(&listed.profile_id);
                    let url = ardia_state::omnibox::url::resolve_input(&later_input, &engine.url);
                    (later_input, url == asked)
                }
            };
            let navigate = || {
                me.dispatch_action(Action::Navigate {
                    tab: later_tab,
                    input,
                })
            };

            let _ = if still_answered {
                passing_gate(navigate)
            } else {
                navigate()
            };
        });
        match settled {
            None => Gated::Done(Box::default()),
            Some(Some(Opening::Cancel)) => Gated::Done(Box::default()),
            Some(Some(Opening::Url(target))) => {
                Gated::Proceed(Box::new(Action::Navigate { tab, input: target }))
            }
            Some(None) => Gated::Proceed(Box::new(Action::Navigate { tab, input })),
        }
    }
}
