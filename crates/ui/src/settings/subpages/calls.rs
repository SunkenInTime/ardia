use crate::settings::SettingsWindowView;
use crate::settings::data::SettingsCall;
use gpui::{Context, Window};
use serde_json::Value;

pub(super) fn call(
    view: &mut SettingsWindowView,
    call: SettingsCall,
    cx: &mut Context<SettingsWindowView>,
    then: impl FnOnce(&mut SettingsWindowView, Result<Value, String>, &mut Context<SettingsWindowView>)
    + 'static,
) {
    let reply = view.host.settings_call(call);
    cx.spawn(async move |this, cx| {
        let result = reply
            .await
            .unwrap_or_else(|_| Err("the browser didn't answer".to_owned()));
        let _ = this.update(cx, |view, cx| {
            then(view, result, cx);
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn call_from_editor(
    view: &mut SettingsWindowView,
    settings_call: SettingsCall,
    cx: &mut Context<SettingsWindowView>,
    then: impl FnOnce(&mut SettingsWindowView, Result<Value, String>, &mut Context<SettingsWindowView>)
    + 'static,
) {
    let editor = view.sub.editor;
    call(view, settings_call, cx, move |view, result, cx| {
        if view.sub.editor == editor {
            then(view, result, cx);
        }
    });
}

pub(super) fn fire(
    view: &mut SettingsWindowView,
    settings_call: SettingsCall,
    cx: &mut Context<SettingsWindowView>,
) {
    call(view, settings_call, cx, |_, _, _| {});
}

pub(super) fn ask_delete(
    view: &mut SettingsWindowView,
    title: String,
    message: &str,
    settings_call: SettingsCall,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let question = crate::host::Confirmation {
        title,
        message: message.to_owned(),
        confirm: "Delete".to_owned(),
        destructive: true,
    };
    confirm_then(view, question, settings_call, window, cx);
}

pub(super) fn confirm_then(
    view: &mut SettingsWindowView,
    question: crate::host::Confirmation,
    settings_call: SettingsCall,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let answer = view.host.confirm_attached(window, cx, question);
    let host = view.host.clone();
    let editor = view.sub.editor;
    cx.spawn(async move |this, cx| {
        if !answer.await.unwrap_or(false) {
            return;
        }
        let deleted = matches!(settings_call, SettingsCall::UninstallExtension { .. });
        let reply = host.settings_call(settings_call);
        let _ = reply.await;
        let _ = this.update(cx, |view, cx| {
            if view.sub.editor == editor {
                view.sub.sheet = None;
                view.sub.fields.clear();
            }
            if deleted {
                view.leave_detail(cx);
            }
            cx.notify();
        });
    })
    .detach();
}
