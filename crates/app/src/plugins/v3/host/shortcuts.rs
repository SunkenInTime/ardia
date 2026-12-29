use std::sync::Arc;

use serde_json::Value;
use shell::{HostModule, Signature};

use super::super::manifest::valid_command;
use super::super::ui::{ShortcutBind, UiOp};
use super::{PluginCtx, STOPPED, options_arg, text_arg};

pub const MODULE: &str = "ardia/shortcuts";
pub const FIRED: &str = "fired";

pub fn module(ctx: &Arc<PluginCtx>) -> HostModule {
    let register_ctx = Arc::clone(ctx);
    let unregister_ctx = Arc::clone(ctx);
    HostModule::new(MODULE)
        .doc("Keyboard shortcuts and chords that run this plugin's commands from any browser window.")
        .async_fn(
            "register",
            Signature::new()
                .param("command", "string")
                .param("keys", "string")
                .param("options", "{ when?: string }")
                .returns("boolean"),
            move |args, responder| {
                if !register_ctx.alive() {
                    return responder.reject(STOPPED);
                }
                let bind = (|| -> Result<ShortcutBind, String> {
                    let command = text_arg(&args, 0, "command")?;
                    if !valid_command(&command) {
                        return Err("command must be a command id".into());
                    }
                    Ok(ShortcutBind {
                        owner: register_ctx.owner(),
                        command,
                        keys: text_arg(&args, 1, "keys")?,
                        when: options_arg(&args, 2)
                            .get("when")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        live: Some(Arc::downgrade(&register_ctx)),
                    })
                })();
                match bind {
                    Ok(bind) => register_ctx
                        .ui
                        .send(UiOp::Bind(Box::new(bind), Some(responder))),
                    Err(problem) => responder.reject(problem),
                }
            },
        )
        .async_fn(
            "unregister",
            Signature::new().param("command", "string").returns("number"),
            move |args, responder| match text_arg(&args, 0, "command") {
                Ok(command) => unregister_ctx.ui.send(UiOp::Unbind {
                    owner: unregister_ctx.owner(),
                    command,
                    reply: Some(responder),
                }),
                Err(problem) => responder.reject(problem),
            },
        )
        .event(FIRED, "{ command: string }")
}
