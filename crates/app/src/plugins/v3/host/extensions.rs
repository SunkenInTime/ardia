use std::sync::Arc;

use serde_json::Value;
use shell::{HostModule, Signature};

use super::super::pillars::{
    CHANGED, CONNECTED, DISCONNECTED, EXTENSIONS_MODULE, MESSAGE, Pillars,
};
use super::{number_arg, text_arg};

pub const NO_BRIDGE: &str =
    "this plugin has no bridge; it needs an unpacked extension or capabilities.scripts";

fn bridged(pillars: &Pillars) -> Result<&Arc<super::super::bridge::Bridge>, String> {
    if pillars.is_retired() {
        return Err(super::STOPPED.into());
    }
    pillars.bridge().ok_or_else(|| NO_BRIDGE.into())
}

pub fn module(pillars: &Arc<Pillars>) -> HostModule {
    let listing = Arc::clone(pillars);
    let reloading = Arc::clone(pillars);
    let sending = Arc::clone(pillars);
    let broadcasting = Arc::clone(pillars);
    let replying = Arc::clone(pillars);
    HostModule::new(EXTENSIONS_MODULE)
        .doc("This plugin's bundled Chrome extensions and the authenticated loopback bridge to them and its page scripts.")
        .sync_fn(
            "list",
            Signature::new().returns(
                "{ extensions: { name: string; profile: string; id: string }[]; clients: { client: number; extension: string }[]; problems: string[] }",
            ),
            move |_| Ok(listing.status()),
        )
        .sync_fn("reload", Signature::new().returns("boolean"), move |_| {
            if reloading.is_retired() {
                return Err(super::STOPPED.into());
            }
            reloading.reload();
            Ok(Value::Bool(true))
        })
        .sync_fn(
            "send",
            Signature::new()
                .param("client", "number")
                .param("topic", "string")
                .param("payload", "unknown")
                .returns("void"),
            move |args| {
                let bridge = bridged(&sending)?;
                let client = number_arg(&args, 0, "client")?;
                let topic = text_arg(&args, 1, "topic")?;
                bridge.send(client, &topic, args.get(2).cloned().unwrap_or(Value::Null))?;
                Ok(Value::Null)
            },
        )
        .sync_fn(
            "broadcast",
            Signature::new()
                .param("topic", "string")
                .param("payload", "unknown")
                .returns("number"),
            move |args| {
                let bridge = bridged(&broadcasting)?;
                let topic = text_arg(&args, 0, "topic")?;
                let sent = bridge.broadcast(&topic, args.get(1).cloned().unwrap_or(Value::Null))?;
                Ok(Value::from(sent))
            },
        )
        .sync_fn(
            "reply",
            Signature::new()
                .param("client", "number")
                .param("requestId", "number")
                .param("payload", "unknown")
                .returns("void"),
            move |args| {
                let bridge = bridged(&replying)?;
                let client = number_arg(&args, 0, "client")?;
                let request = number_arg(&args, 1, "requestId")?;
                bridge.respond(client, request, Ok(args.get(2).cloned().unwrap_or(Value::Null)))?;
                Ok(Value::Null)
            },
        )
        .event(
            MESSAGE,
            "{ client: number; topic: string; payload: unknown; source: \"background\" | \"content\" | \"main\"; requestId: number | null }",
        )
        .event(CONNECTED, "{ client: number; extension: string }")
        .event(DISCONNECTED, "{ client: number }")
        .event(
            CHANGED,
            "{ extensions: { name: string; profile: string; id: string }[]; clients: unknown[]; problems: string[] }",
        )
}
