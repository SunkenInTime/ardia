use std::collections::HashSet;

use state::automation_rules::{
    ApprovalRule, Approvals, HOOKS_FILE, approval_for, launch_action_approval,
};
use state::windows::{Toast, ToastKind};
use state::{Action, BrowserState, WindowId};
use ui::popovers::toast::{TOAST_MS, next_toast_id};

use crate::coordinator::AppCoordinator;

pub const CONFIG_FILE: &str = "config.json";
pub const WHERE: &str = "Settings › Advanced › Automation";
const ICON: &str = "lock.fill";

#[derive(Debug, Default)]
pub struct Notices {
    offered: Vec<(&'static str, HashSet<String>)>,
    unshown: Vec<(&'static str, HashSet<String>)>,
    released: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub window: WindowId,
    pub message: String,
}

pub fn notice_text(sources: &[&str], rules: &[ApprovalRule]) -> String {
    let what = match rules {
        [rule] => format!("“{}” waits", rule.name),
        _ => format!("{} automation rules wait", rules.len()),
    };
    format!("{}: {what} for your approval\n{WHERE}", sources.join(", "))
}

pub fn notice_toast(message: String, now: i64) -> Toast {
    Toast {
        id: next_toast_id(),
        kind: ToastKind::Info,
        message,
        action: None,
        icon: Some(ICON.to_owned()),
        created_at: now,
        expires_at: Some(now + TOAST_MS),
    }
}

pub fn notice_window(state: &BrowserState) -> Option<WindowId> {
    state
        .focus_order
        .iter()
        .chain(state.window_order.iter())
        .find(|id| state.window(id.as_str()).is_some_and(|w| w.kind.has_tabs()))
        .cloned()
}

fn entry<'a>(
    list: &'a mut Vec<(&'static str, HashSet<String>)>,
    source: &'static str,
) -> &'a mut HashSet<String> {
    let at = match list.iter().position(|(s, _)| *s == source) {
        Some(at) => at,
        None => {
            list.push((source, HashSet::new()));
            list.len() - 1
        }
    };
    &mut list[at].1
}

impl Notices {
    pub fn waiting_release(&self) -> bool {
        !self.released || !self.unshown.is_empty()
    }

    pub fn offer(
        &mut self,
        source: &'static str,
        rules: &[ApprovalRule],
        approvals: &Approvals,
    ) -> Vec<ApprovalRule> {
        let offered = entry(&mut self.offered, source);
        let before =
            std::mem::replace(offered, rules.iter().map(|rule| rule.key.clone()).collect());
        approvals
            .pending(rules)
            .into_iter()
            .filter(|rule| !before.contains(&rule.key))
            .collect()
    }

    pub fn notice_all(
        &mut self,
        fresh: Vec<(&'static str, Vec<ApprovalRule>)>,
        window: Option<WindowId>,
    ) -> Option<Notice> {
        let fresh: Vec<(&'static str, Vec<ApprovalRule>)> = fresh
            .into_iter()
            .filter(|(_, rules)| !rules.is_empty())
            .collect();
        let window = window.filter(|_| self.released);
        let Some(window) = window else {
            for (source, rules) in &fresh {
                self.notice(source, rules, None);
            }
            return None;
        };
        if fresh.is_empty() {
            return None;
        }
        let sources: Vec<&str> = fresh.iter().map(|(source, _)| *source).collect();
        self.unshown.retain(|(s, _)| !sources.contains(s));
        let rules: Vec<ApprovalRule> = fresh.into_iter().flat_map(|(_, rules)| rules).collect();
        Some(Notice {
            window,
            message: notice_text(&sources, &rules),
        })
    }

    pub fn notice(
        &mut self,
        source: &'static str,
        fresh: &[ApprovalRule],
        window: Option<WindowId>,
    ) -> Option<Notice> {
        if fresh.is_empty() {
            return None;
        }
        let window = window.filter(|_| self.released);
        let Some(window) = window else {
            entry(&mut self.unshown, source).extend(fresh.iter().map(|r| r.key.clone()));
            telemetry::counts::count("approval_notices_deferred");
            return None;
        };
        self.unshown.retain(|(s, _)| *s != source);
        Some(Notice {
            window,
            message: notice_text(&[source], fresh),
        })
    }

    pub fn release(
        &mut self,
        window: Option<WindowId>,
        waiting: &[ApprovalRule],
    ) -> Option<Notice> {
        self.released = true;
        let window = window?;
        if self.unshown.is_empty() {
            return None;
        }
        let mut sources: Vec<&str> = Vec::new();
        let mut rules: Vec<ApprovalRule> = Vec::new();
        for (source, keys) in std::mem::take(&mut self.unshown) {
            let still: Vec<ApprovalRule> = waiting
                .iter()
                .filter(|r| keys.contains(&r.key) && !rules.iter().any(|had| had.key == r.key))
                .cloned()
                .collect();
            if still.is_empty() {
                continue;
            }
            sources.push(source);
            rules.extend(still);
        }
        (!rules.is_empty()).then(|| Notice {
            window,
            message: notice_text(&sources, &rules),
        })
    }
}

pub fn offered_by_source(
    hooks: &[state::automation_rules::HookSpec],
    launch_actions: &[String],
) -> [(&'static str, Vec<ApprovalRule>); 2] {
    [
        (HOOKS_FILE, hooks.iter().filter_map(approval_for).collect()),
        (
            CONFIG_FILE,
            launch_actions
                .iter()
                .filter_map(|e| launch_action_approval(e))
                .collect(),
        ),
    ]
}

impl AppCoordinator {
    fn show_notice(&self, notice: Notice) {
        self.dispatch_quietly(Action::PushToast {
            window: notice.window,
            toast: notice_toast(notice.message, state::store::now_ms()),
        });
    }

    pub(crate) fn check_approval_notices(&self, launch: bool) {
        let state = self.store().snapshot();
        let window = notice_window(&state);
        let notice = self.with_rule_notices(|loaded_hooks, approvals, notices| {
            let fresh: Vec<(&'static str, Vec<ApprovalRule>)> =
                offered_by_source(loaded_hooks, &state.settings.launch_actions)
                    .into_iter()
                    .filter(|(source, _)| launch || *source == HOOKS_FILE)
                    .map(|(source, rules)| (source, notices.offer(source, &rules, approvals)))
                    .collect();
            notices.notice_all(fresh, window)
        });
        if let Some(notice) = notice.flatten() {
            self.show_notice(notice);
        }
    }

    pub(crate) fn release_approval_notices(&self) {
        if !self.rule_notices_waiting() {
            return;
        }
        let state = self.store().snapshot();
        let window = notice_window(&state);
        let notice = self.with_rule_notices(|loaded_hooks, approvals, notices| {
            let waiting: Vec<ApprovalRule> =
                offered_by_source(loaded_hooks, &state.settings.launch_actions)
                    .into_iter()
                    .flat_map(|(_, rules)| approvals.pending(&rules))
                    .collect();
            notices.release(window, &waiting)
        });
        if let Some(notice) = notice.flatten() {
            self.show_notice(notice);
        }
    }
}

#[cfg(test)]
mod tests;
