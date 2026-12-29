use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use shell::{HostModule, Responder, Signature};
use state::TabId;

use super::super::env::DevtoolsOp;
use super::{PluginCtx, STOPPED, number_arg, text_arg};

pub const MODULE: &str = "ardia/cdp";
pub const MAX_SESSIONS: usize = 8;
pub const CLOSED_UNSEEN_KEPT: usize = 1024;
pub const CLOSED_AS_IT_OPENED: &str = "the tab closed as its DevTools session opened";

pub fn owner_for(id: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(id.as_bytes());
    let short: String = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("v3.{short}")
}

#[derive(Default)]
struct RouteBook {
    live: HashMap<i64, Weak<PluginCtx>>,
    closed_unseen: VecDeque<i64>,
    opening: usize,
}

impl RouteBook {
    fn opened(&mut self) {
        self.opening = self.opening.saturating_sub(1);
        if self.opening == 0 {
            self.closed_unseen.clear();
        }
    }
}

#[derive(Default)]
pub struct Routes {
    book: Mutex<RouteBook>,
}

impl Routes {
    fn begin_open(&self) {
        self.book.lock().opening += 1;
    }

    fn abandon_open(&self) {
        self.book.lock().opened();
    }

    fn claim(&self, session: i64, ctx: Weak<PluginCtx>) -> bool {
        let mut book = self.book.lock();
        let seen_at = book.closed_unseen.iter().position(|kept| *kept == session);
        let closed = seen_at
            .and_then(|at| book.closed_unseen.remove(at))
            .is_some();
        if !closed {
            book.live.insert(session, ctx);
        }
        book.opened();
        !closed
    }

    fn remove(&self, session: i64) {
        self.book.lock().live.remove(&session);
    }

    pub fn route(&self, payload: &Value) -> bool {
        let Some(session) = payload.get("session").and_then(Value::as_i64) else {
            return false;
        };
        let target = {
            let mut book = self.book.lock();
            let target = book.live.get(&session).cloned();
            if target.is_none() && book.opening > 0 && payload.get("closed").is_some() {
                if book.closed_unseen.len() >= CLOSED_UNSEEN_KEPT {
                    book.closed_unseen.pop_front();
                }
                book.closed_unseen.push_back(session);
            }
            target
        };
        let Some(target) = target else {
            return false;
        };
        let Some(ctx) = target.upgrade() else {
            self.remove(session);
            return true;
        };
        if let Some(reason) = payload.get("closed") {
            self.remove(session);
            ctx.cdp.forget(session);
            ctx.emit(
                MODULE,
                "detached",
                &json!({ "session": session, "reason": reason }),
            );
            return true;
        }
        let Some(method) = payload.get("method").and_then(Value::as_str) else {
            return true;
        };
        let mut event = Map::new();
        event.insert("session".into(), json!(session));
        event.insert("method".into(), json!(method));
        if payload.get("cut") == Some(&Value::Bool(true)) {
            event.insert("cut".into(), Value::Bool(true));
        } else {
            event.insert(
                "params".into(),
                payload.get("params").cloned().unwrap_or(json!({})),
            );
        }
        if let Some(child) = payload.get("sessionId").filter(|value| value.is_string()) {
            event.insert("sessionId".into(), child.clone());
        }
        ctx.emit(MODULE, "event", &Value::Object(event));
        true
    }
}

#[derive(Default)]
struct Book {
    live: HashMap<i64, String>,
    opening: usize,
}

#[derive(Default)]
pub struct Sessions {
    book: Mutex<Book>,
}

impl Sessions {
    fn reserve(&self) -> bool {
        let mut book = self.book.lock();
        if book.live.len() + book.opening >= MAX_SESSIONS {
            return false;
        }
        book.opening += 1;
        true
    }

    fn settle(&self, opened: Option<(i64, String)>, alive: impl FnOnce() -> bool) -> bool {
        let mut book = self.book.lock();
        book.opening = book.opening.saturating_sub(1);
        let Some((session, profile)) = opened else {
            return false;
        };
        if !alive() {
            return false;
        }
        book.live.insert(session, profile);
        true
    }

    pub fn profile(&self, session: i64) -> Option<String> {
        self.book.lock().live.get(&session).cloned()
    }

    fn forget(&self, session: i64) -> Option<String> {
        self.book.lock().live.remove(&session)
    }

    fn drain(&self) -> Vec<(i64, String)> {
        self.book.lock().live.drain().collect()
    }
}

fn method_name(method: &str) -> bool {
    let Some((domain, name)) = method.split_once('.') else {
        return false;
    };
    let part = |text: &str| {
        text.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && text.len() <= 64
            && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    part(domain) && part(name)
}

fn close_quietly(ctx: &PluginCtx, session: i64, profile: String) {
    ctx.env.devtools(
        DevtoolsOp::Close {
            session,
            owner: owner_for(&ctx.id),
            profile,
        },
        Box::new(|_| {}),
    );
}

fn attach(ctx: &Arc<PluginCtx>, args: &[Value], responder: Responder) {
    if !ctx.alive() {
        return responder.reject(STOPPED);
    }
    let tab = match text_arg(args, 0, "tabId") {
        Ok(tab) => TabId::new(tab),
        Err(problem) => return responder.reject(problem),
    };
    if !ctx.cdp.reserve() {
        return responder.reject(format!(
            "a plugin keeps at most {MAX_SESSIONS} DevTools sessions"
        ));
    }
    let weak = Arc::downgrade(ctx);
    let opener = Arc::clone(ctx);
    ctx.audit.record("cdp", &format!("attach {tab}"));
    ctx.cdp_routes.begin_open();
    ctx.env.devtools(
        DevtoolsOp::Open {
            tab,
            owner: owner_for(&ctx.id),
        },
        Box::new(move |outcome| {
            let opened = match outcome {
                Ok(opened) => opened,
                Err(problem) => {
                    opener.cdp_routes.abandon_open();
                    opener.cdp.settle(None, || false);
                    return responder.reject(problem);
                }
            };
            let session = opened["session"].as_i64().unwrap_or(0);
            let profile = opened["profile"].as_str().unwrap_or_default().to_owned();
            let mut closed_first = false;
            let mut claimed = false;
            let kept = opener.cdp.settle(Some((session, profile.clone())), || {
                if !opener.alive() {
                    return false;
                }
                claimed = true;
                closed_first = !opener.cdp_routes.claim(session, weak);
                !closed_first
            });
            if !claimed {
                opener.cdp_routes.abandon_open();
            }
            if closed_first {
                return responder.reject(CLOSED_AS_IT_OPENED);
            }
            if !kept {
                close_quietly(&opener, session, profile);
                return responder.reject(STOPPED);
            }
            telemetry::plugins_v3::note(telemetry::plugins_v3::Event::CdpSessionOpened);
            responder.resolve(json!({
                "session": session,
                "targetId": opened["targetId"].clone(),
            }));
        }),
    );
}

pub fn local_file_refusal(method: &str, params: Option<&Value>) -> Option<String> {
    let domain = method.split_once('.').map_or(method, |(domain, _)| domain);
    let named = |known: &str| method.eq_ignore_ascii_case(known);
    let file_url = || {
        params
            .and_then(|params| params.get("url"))
            .and_then(Value::as_str)
            .is_some_and(super::super::env::shows_local_file)
    };
    let reaches_disk = named("DOM.setFileInputFiles")
        || named("Page.setDownloadBehavior")
        || named("Browser.setDownloadBehavior")
        || domain.eq_ignore_ascii_case("FileSystem")
        || ((named("Network.loadNetworkResource") || named("Page.navigate")) && file_url());
    reaches_disk.then(|| {
        format!("{method} reaches files on this computer, which plugins can't do over DevTools")
    })
}

fn prepared_send(ctx: &PluginCtx, args: &[Value]) -> Result<DevtoolsOp, String> {
    let session = number_arg(args, 0, "session")? as i64;
    let profile = ctx
        .cdp
        .profile(session)
        .ok_or_else(|| format!("there's no DevTools session {session}"))?;
    let method = text_arg(args, 1, "method")?;
    if !method_name(&method) {
        return Err("method must be a DevTools method like Page.navigate".into());
    }
    let params = match args.get(2) {
        None | Some(Value::Null) => None,
        Some(value @ Value::Object(_)) => Some(value.clone()),
        Some(_) => return Err("params must be an object".into()),
    };
    if let Some(refusal) = local_file_refusal(&method, params.as_ref()) {
        return Err(refusal);
    }
    let child = match args.get(3) {
        None | Some(Value::Null) => None,
        Some(Value::String(child))
            if (1..=128).contains(&child.len())
                && child.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            Some(child.clone())
        }
        Some(_) => return Err("sessionId must come from Target.attachedToTarget".into()),
    };
    Ok(DevtoolsOp::Send {
        session,
        owner: owner_for(&ctx.id),
        profile,
        method,
        params,
        child,
    })
}

fn settled(responder: Responder) -> super::super::env::Done {
    Box::new(move |outcome| match outcome {
        Ok(value) => responder.resolve(value),
        Err(problem) => responder.reject(problem),
    })
}

pub fn module(ctx: &Arc<PluginCtx>) -> HostModule {
    {
        let weak = Arc::downgrade(ctx);
        ctx.teardown.on_close(Box::new(move || {
            let Some(ctx) = weak.upgrade() else {
                return;
            };
            for (session, profile) in ctx.cdp.drain() {
                ctx.cdp_routes.remove(session);
                close_quietly(&ctx, session, profile);
            }
        }));
    }
    let attach_ctx = Arc::clone(ctx);
    let send_ctx = Arc::clone(ctx);
    let detach_ctx = Arc::clone(ctx);
    HostModule::new(MODULE)
        .doc("Chrome DevTools Protocol sessions on tabs. Private tabs are never reachable.")
        .async_fn(
            "attach",
            Signature::new()
                .param("tabId", "string")
                .returns("{ session: number; targetId: string | null }"),
            move |args, responder| attach(&attach_ctx, &args, responder),
        )
        .async_fn(
            "send",
            Signature::new()
                .param("session", "number")
                .param("method", "string")
                .param("params", "Record<string, unknown>")
                .param("sessionId", "string")
                .returns("unknown"),
            move |args, responder| match prepared_send(&send_ctx, &args) {
                Ok(op) => send_ctx.env.devtools(op, settled(responder)),
                Err(problem) => responder.reject(problem),
            },
        )
        .async_fn(
            "detach",
            Signature::new().param("session", "number").returns("boolean"),
            move |args, responder| {
                let session = match number_arg(&args, 0, "session") {
                    Ok(session) => session as i64,
                    Err(problem) => return responder.reject(problem),
                };
                let Some(profile) = detach_ctx.cdp.forget(session) else {
                    return responder.resolve(Value::Bool(false));
                };
                detach_ctx.cdp_routes.remove(session);
                detach_ctx.env.devtools(
                    DevtoolsOp::Close {
                        session,
                        owner: owner_for(&detach_ctx.id),
                        profile,
                    },
                    Box::new(move |outcome| match outcome {
                        Ok(_) => responder.resolve(Value::Bool(true)),
                        Err(problem) => responder.reject(problem),
                    }),
                );
            },
        )
        .event(
            "event",
            "{ session: number; method: string; params?: unknown; sessionId?: string; cut?: boolean }",
        )
        .event("detached", "{ session: number; reason: unknown }")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owners_fit_the_engine_owner_rules_and_methods_are_checked() {
        let owner = owner_for(&"x".repeat(64));
        assert!(owner.len() <= 64);
        assert!(owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'));
        assert_ne!(owner_for("a"), owner_for("b"));
        assert!(method_name("Page.navigate"));
        assert!(method_name("Runtime.evaluate"));
        assert!(!method_name("Page"));
        assert!(!method_name("Page.navigate;rm"));
        assert!(
            !Routes::default()
                .route(&json!({ "session": 999_999, "method": "Page.loadEventFired" }))
        );
    }

    fn held(sessions: &Sessions) -> usize {
        let book = sessions.book.lock();
        book.live.len() + book.opening
    }

    #[test]
    fn plugin_sessions_open_without_local_file_access_and_file_methods_are_refused() {
        let args = super::super::super::env::plugin_open_args(12, "v3.abc");
        assert_eq!(args["localFiles"], json!(false));
        assert_eq!(args["scope"], json!("full"));
        assert_eq!(args["tab"], json!(12));
        for method in [
            "DOM.setFileInputFiles",
            "Page.setDownloadBehavior",
            "Browser.setDownloadBehavior",
            "FileSystem.requestDirectory",
            "dom.setfileinputfiles",
        ] {
            assert!(local_file_refusal(method, None).is_some(), "{method}");
        }
        for url in ["file:///etc/passwd", "  FILE:///Users/me/.ssh/id_ed25519"] {
            let params = json!({ "url": url, "frameId": "f" });
            assert!(
                local_file_refusal("Network.loadNetworkResource", Some(&params)).is_some(),
                "{url}"
            );
        }
        let web = json!({ "url": "https://example.com/app.js" });
        assert!(local_file_refusal("Network.loadNetworkResource", Some(&web)).is_none());
        assert!(local_file_refusal("Page.navigate", Some(&web)).is_none());
        assert!(local_file_refusal("Runtime.evaluate", None).is_none());
        for url in ["file:///x", "  FILE:///Users/me/.ssh/id_ed25519"] {
            assert!(
                local_file_refusal("Page.navigate", Some(&json!({ "url": url }))).is_some(),
                "{url}"
            );
        }
    }

    #[test]
    fn a_session_closed_before_its_open_settles_never_holds_a_slot() {
        let routes = Routes::default();
        let sessions = Sessions::default();
        assert!(sessions.reserve());
        routes.begin_open();
        assert!(
            !routes.route(&json!({ "session": 77, "closed": "target_closed" })),
            "no plugin owns it yet, so the CLI router sees it too"
        );
        let mut closed_first = false;
        let kept = sessions.settle(Some((77, "p".into())), || {
            closed_first = !routes.claim(77, Weak::new());
            !closed_first
        });
        assert!(!kept && closed_first);
        assert_eq!(held(&sessions), 0, "the dead session frees its slot");
        assert!(sessions.profile(77).is_none());
        assert!(
            !routes.route(&json!({ "session": 77, "method": "Page.loadEventFired" })),
            "no route was left behind"
        );
        routes.begin_open();
        assert!(
            routes.claim(77, Weak::new()),
            "a closed id is only skipped once"
        );
        routes.remove(77);
        routes.begin_open();
        for session in 1000..1000 + CLOSED_UNSEEN_KEPT as i64 + 8 {
            routes.route(&json!({ "session": session, "closed": "gone" }));
        }
        assert!(routes.book.lock().closed_unseen.len() <= CLOSED_UNSEEN_KEPT);
        assert!(
            routes.claim(1000, Weak::new()),
            "the oldest unseen close was evicted"
        );
        assert!(
            routes.book.lock().closed_unseen.is_empty(),
            "nothing is kept once no open is in flight"
        );
    }

    #[test]
    fn cli_close_churn_never_evicts_a_plugin_open_s_early_close() {
        let routes = Routes::default();
        for session in 0..CLOSED_UNSEEN_KEPT as i64 * 4 {
            assert!(!routes.route(&json!({ "session": session, "closed": "cli" })));
        }
        assert!(
            routes.book.lock().closed_unseen.is_empty(),
            "CLI closes aren't kept while no plugin open is in flight"
        );
        routes.begin_open();
        routes.route(&json!({ "session": 7, "closed": "target_closed" }));
        for session in 100..100 + CLOSED_UNSEEN_KEPT as i64 / 2 {
            routes.route(&json!({ "session": session, "closed": "cli" }));
        }
        assert!(
            !routes.claim(7, Weak::new()),
            "the early close survived the churn"
        );
        assert!(routes.book.lock().closed_unseen.is_empty());
        routes.begin_open();
        routes.abandon_open();
        assert_eq!(routes.book.lock().opening, 0);
    }

    #[test]
    fn reserved_slots_cap_concurrent_opens_and_a_failed_open_gives_its_slot_back() {
        let sessions = Sessions::default();
        for _ in 0..MAX_SESSIONS {
            assert!(sessions.reserve());
        }
        assert!(!sessions.reserve(), "pending opens count against the cap");
        assert!(!sessions.settle(None, || true));
        assert!(sessions.reserve(), "a failed open frees its slot");
        assert!(sessions.settle(Some((7, "p".into())), || true));
        assert_eq!(held(&sessions), MAX_SESSIONS);
        assert!(!sessions.settle(Some((8, "p".into())), || false));
        assert_eq!(held(&sessions), MAX_SESSIONS - 1);
        assert_eq!(sessions.forget(7), Some("p".into()));
        assert_eq!(held(&sessions), MAX_SESSIONS - 2);
    }
}
