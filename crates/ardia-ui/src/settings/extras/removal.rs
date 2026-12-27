use std::collections::HashMap;
use std::time::Duration;

use futures::future::{Either, select};
use gpui::{Context, Window};

use super::RemovalNote;
use crate::host::{Confirmation, PluginCommand, PluginDetail};
use crate::plugins::model::{PluginRemoval, SecretsLeft};
use crate::settings::SettingsWindowView;
use crate::settings::subpages::Detail;

const SECRETS_ANSWER_DEADLINE: Duration = Duration::from_secs(10);

pub(super) fn remove_plugin(
    view: &mut SettingsWindowView,
    name: String,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let Some(detail) = view.host.plugin_detail(&name) else {
        return;
    };
    let official = detail.official;
    let title = detail.title.clone();
    let consent = ardia_telemetry::counts::consent_in_scope();
    view.extras.removal_notes.remove(&name);
    let confirmed = view.host.plugin_removal_identity(&name);
    let answer = view
        .host
        .confirm_attached(window, cx, removal_question(&detail));
    cx.spawn(async move |this, cx| {
        if !answer.await.unwrap_or(false) {
            ardia_telemetry::counts::add_for(consent.as_ref(), "plugin_removals_cancelled", 1);
            return;
        }
        let Ok(Some(removing)) = this.update(cx, |view, cx| {
            if view.extras.removing.contains(&name) {
                return None;
            }
            view.extras.removing.push(name.clone());
            view.extras.relinking.remove(&name);
            cx.notify();
            Some(match &confirmed {
                Some(confirmed) => view.host.remove_confirmed_plugin(&name, confirmed),
                None => {
                    view.host.plugin_command(&name, PluginCommand::Remove);
                    let (tell, removal) = futures::channel::oneshot::channel();
                    let _ = tell.send(PluginRemoval {
                        removed: true,
                        ..PluginRemoval::default()
                    });
                    removal
                }
            })
        }) else {
            return;
        };
        let removal = removing.await.unwrap_or_default();
        if removal.removed && confirmed.is_some() {
            ardia_telemetry::counts::add_for(consent.as_ref(), "plugin_removals", 1);
        }
        let Ok(secrets) = this.update(cx, |view, cx| {
            view.extras.removing.retain(|removing| *removing != name);
            if removal.removed && view.detail() == Some(&Detail::Plugin(name.clone())) {
                view.leave_detail(cx);
            }
            match (official, removal.reason) {
                (true, Some(reason)) => {
                    view.extras.official_failures.insert(name.clone(), reason);
                }
                (true, None) => {
                    view.extras.official_failures.remove(&name);
                }
                (false, Some(reason)) => {
                    view.extras.removal_notes.insert(
                        name.clone(),
                        RemovalNote {
                            removed: removal.removed,
                            title,
                            reason,
                        },
                    );
                }
                (false, None) => {}
            }
            cx.notify();
            removal.secrets
        }) else {
            return;
        };
        let Some(secrets) = secrets else {
            return;
        };
        let SecretsLeft {
            meanwhile,
            mut left,
        } = secrets;
        let deadline = cx.background_executor().timer(SECRETS_ANSWER_DEADLINE);
        let quick = match select(&mut left, deadline).await {
            Either::Left((answer, _)) => Some(answer),
            Either::Right(_) => None,
        };
        let answer = match quick {
            Some(answer) => answer,
            None => {
                let _ = this.update(cx, |view, cx| {
                    if view.host.plugin_detail(&name).is_none() {
                        say(&mut view.extras.official_failures, &name, &meanwhile);
                        cx.notify();
                    }
                });
                left.await
            }
        };
        let answer = answer.unwrap_or_else(|_| Some(meanwhile.clone()));
        let _ = this.update(cx, |view, cx| {
            unsay(&mut view.extras.official_failures, &name, &meanwhile);
            if let Some(left) = answer {
                say(&mut view.extras.official_failures, &name, &left);
            }
            cx.notify();
        });
    })
    .detach();
}

fn say(notes: &mut HashMap<String, String>, name: &str, text: &str) {
    let note = notes.entry(name.to_owned()).or_default();
    if !note.is_empty() {
        note.push(' ');
    }
    note.push_str(text);
}

fn unsay(notes: &mut HashMap<String, String>, name: &str, text: &str) {
    let Some(kept) = notes.get(name).and_then(|note| note.strip_suffix(text)) else {
        return;
    };
    let kept = kept.trim_end().to_owned();
    if kept.is_empty() {
        notes.remove(name);
    } else {
        notes.insert(name.to_owned(), kept);
    }
}

fn removal_question(detail: &PluginDetail) -> Confirmation {
    Confirmation {
        title: format!("Remove {}?", detail.title),
        message: if detail.official {
            "Its download and its commands on your PATH are removed. Its data and secrets stay, so installing it again picks up where you left off.".to_owned()
        } else {
            "It's deleted from Ardia's plugins folder along with the access you gave it. Its data stays."
                .to_owned()
        },
        confirm: "Remove".to_owned(),
        destructive: true,
    }
}
