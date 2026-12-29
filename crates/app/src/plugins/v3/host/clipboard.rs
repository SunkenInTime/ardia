use std::sync::Arc;

use shell::{HostModule, Signature};

use super::super::ui::UiOp;
use super::{PluginCtx, STOPPED, text_arg};

pub fn module(ctx: &Arc<PluginCtx>) -> HostModule {
    let read_ctx = Arc::clone(ctx);
    let write_ctx = Arc::clone(ctx);
    HostModule::new("ardia/clipboard")
        .doc("Reads and writes clipboard text. Hidden and test instances use a private clipboard.")
        .async_fn(
            "readText",
            Signature::new().returns("string | null"),
            move |_, responder| {
                if !read_ctx.alive() {
                    return responder.reject(STOPPED);
                }
                read_ctx.ui.send(UiOp::ReadClipboard(responder));
            },
        )
        .async_fn(
            "writeText",
            Signature::new().param("text", "string").returns("void"),
            move |args, responder| {
                if !write_ctx.alive() {
                    return responder.reject(STOPPED);
                }
                match text_arg(&args, 0, "text") {
                    Ok(text) => write_ctx.ui.send(UiOp::WriteClipboard(text, responder)),
                    Err(problem) => responder.reject(problem),
                }
            },
        )
}
