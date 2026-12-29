use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;
use shell::{HostModule, Signature};

use super::super::pillars::{Pillars, SCRIPTS_MODULE};
use super::super::scripts::{parse_script, parse_style};
use super::{STOPPED, text_arg};

const SCRIPT_TS: &str = "{ id?: string; matches: string[]; excludeMatches?: string[]; code: string; runAt?: \"document_start\" | \"document_end\" | \"document_idle\"; world?: \"ISOLATED\" | \"MAIN\"; allFrames?: boolean }";
const STYLE_TS: &str = "{ id?: string; matches: string[]; excludeMatches?: string[]; css: string; allFrames?: boolean }";

fn live(pillars: &Arc<Pillars>) -> Result<(), String> {
    if pillars.is_retired() {
        Err(STOPPED.into())
    } else if pillars.manifest().capabilities.scripts.is_none() {
        Err("page scripts and styles access is turned off".into())
    } else {
        Ok(())
    }
}

pub fn module(pillars: &Arc<Pillars>) -> HostModule {
    let counter = Arc::new(AtomicU64::new(1));
    let declared = pillars.manifest().capabilities.scripts.clone();
    let register_script = (Arc::clone(pillars), Arc::clone(&counter), declared.clone());
    let register_style = (Arc::clone(pillars), counter, declared);
    let update_style = Arc::clone(pillars);
    let drop_script = Arc::clone(pillars);
    let drop_style = Arc::clone(pillars);
    let listing = Arc::clone(pillars);
    HostModule::new(SCRIPTS_MODULE)
        .doc("Userscripts and userstyles on the http(s) sites this plugin lists, live in Chromium and WebKit tabs.")
        .sync_fn(
            "registerScript",
            Signature::new().param("script", SCRIPT_TS).returns("string"),
            move |args| {
                let (pillars, counter, declared) = &register_script;
                live(pillars)?;
                let fallback = format!("runtime-script-{}", counter.fetch_add(1, Ordering::AcqRel));
                let script = parse_script(
                    args.first().unwrap_or(&Value::Null),
                    declared.as_deref(),
                    fallback,
                )?;
                let id = script.id.clone();
                pillars.scripts.lock().put_script(script)?;
                pillars.scripts_changed();
                Ok(Value::String(id))
            },
        )
        .sync_fn(
            "unregisterScript",
            Signature::new().param("id", "string").returns("boolean"),
            move |args| {
                live(&drop_script)?;
                let id = text_arg(&args, 0, "id")?;
                let gone = drop_script.scripts.lock().remove_script(&id);
                if gone {
                    drop_script.scripts_changed();
                }
                Ok(Value::Bool(gone))
            },
        )
        .sync_fn(
            "registerStyle",
            Signature::new().param("style", STYLE_TS).returns("string"),
            move |args| {
                let (pillars, counter, declared) = &register_style;
                live(pillars)?;
                let fallback = format!("runtime-style-{}", counter.fetch_add(1, Ordering::AcqRel));
                let style = parse_style(
                    args.first().unwrap_or(&Value::Null),
                    declared.as_deref(),
                    fallback,
                )?;
                let id = style.id.clone();
                pillars.scripts.lock().put_style(style)?;
                pillars.scripts_changed();
                Ok(Value::String(id))
            },
        )
        .sync_fn(
            "updateStyle",
            Signature::new()
                .param("id", "string")
                .param("css", "string")
                .returns("void"),
            move |args| {
                live(&update_style)?;
                let id = text_arg(&args, 0, "id")?;
                let css = text_arg(&args, 1, "css")?;
                update_style.scripts.lock().update_style(&id, css)?;
                update_style.scripts_changed();
                Ok(Value::Null)
            },
        )
        .sync_fn(
            "unregisterStyle",
            Signature::new().param("id", "string").returns("boolean"),
            move |args| {
                live(&drop_style)?;
                let id = text_arg(&args, 0, "id")?;
                let gone = drop_style.scripts.lock().remove_style(&id);
                if gone {
                    drop_style.scripts_changed();
                }
                Ok(Value::Bool(gone))
            },
        )
        .sync_fn(
            "list",
            Signature::new().returns("{ scripts: unknown[]; styles: unknown[] }"),
            move |_| Ok(listing.scripts.lock().list()),
        )
}
