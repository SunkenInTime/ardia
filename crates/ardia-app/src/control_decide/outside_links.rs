use ardia_state::air_traffic::LinkSource;
use ardia_state::automation_rules::HookSpec;

use super::{
    Found, LinkVerdict, Opening, OpeningAsk, deciding, hook_active, link_answer, link_applies,
    link_data, link_rule, program_data, request,
};
use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn decide_outside_opening_then(
        &self,
        ask: OpeningAsk,
        then: impl FnOnce(&AppCoordinator, Option<Opening>) + 'static,
    ) {
        self.with_link_rules(move |me, rules| me.decide_opening_by(|_| rules, ask, then));
    }

    pub(crate) fn decide_link_then(
        &self,
        url: String,
        source: LinkSource,
        then: impl FnOnce(&AppCoordinator, Option<LinkVerdict>) + 'static,
    ) {
        self.with_link_rules(move |me, (hooks, approvals)| {
            let state = me.store().snapshot();
            let active = |hook: &HookSpec| hook_active(&approvals, hook);
            let found = deciding(
                &hooks,
                &active,
                "link.opening",
                |h| link_applies(h, &url, &source),
                |h| link_rule(&state, h),
            );
            let shown = link_data(&url, &source);
            let hook = match found {
                None | Some(Found::Verdict(None)) => return then(me, None),
                Some(Found::Verdict(verdict)) => return then(me, verdict),
                Some(Found::Program(hook)) => hook,
            };
            let data = program_data(&hook, shown);
            let Some(asked) = request(&me.clock(), &hook, "link.opening", data) else {
                return then(me, None);
            };
            let weak = me.weak();
            me.spawn(async move {
                let answer = asked.answer.await.ok().flatten();
                let Some(me) = weak.upgrade() else {
                    return;
                };
                let state = me.store().snapshot();
                let verdict = answer
                    .filter(|a| !a.is_null())
                    .and_then(|a| link_answer(&state, &a));
                then(&me, verdict);
            });
        });
    }
}
