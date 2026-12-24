use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ardia_state::TabId;
use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
};
use windows::core::{HSTRING, Interface as _};

use super::{Page, WebKitEvent, text};
use crate::services::{
    AUTOFILL_HANDLER, AUTOFILL_SCRIPT, FrameOrder, LOGINS_SCRIPT, MAX_MESSAGE, NOTIFY_PAGE_SCRIPT,
    NOTIFY_WORLD_SCRIPT, OWNED_KINDS, PAGE_MEDIA_SCRIPT, PageMessage, WORLD_SCRIPT, parse_body,
};

const WORLD: &str = "ardia";
const BINDING: &str = "ardiaPost";
const SHIM: &str = include_str!("../../../assets/edge/bridge.js");
const KEYS_SCRIPT: &str = include_str!("../../../assets/edge/page.js");
const MAIN_WORLD_SCRIPT: &str = include_str!("../../../assets/edge/main_world.js");

const QUIET: &str = "document.dispatchEvent(new CustomEvent(\"ardia:quiet\"));";

pub(super) type Session = Option<String>;

#[derive(Clone)]
struct Frame {
    session: Session,
    context: i64,
    main: bool,
    secure: bool,
}

thread_local! {
    static FRAMES: RefCell<HashMap<(TabId, String), Frame>> = RefCell::default();
    static ORDER: RefCell<FrameOrder> = RefCell::default();
}

pub(super) fn ask(
    web: &ICoreWebView2,
    session: Option<&str>,
    method: &str,
    arguments: &Value,
    done: impl FnOnce(Option<Value>) + 'static,
) {
    let slot = Rc::new(RefCell::new(Some(done)));
    let answer = slot.clone();
    let handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, reply| {
            let reply = result.ok().and_then(|()| serde_json::from_str(&reply).ok());
            if let Some(done) = answer.borrow_mut().take() {
                done(reply);
            }
            Ok(())
        }));
    let method = HSTRING::from(method);
    let arguments = HSTRING::from(arguments.to_string());
    let asked = match session {
        None => unsafe { web.CallDevToolsProtocolMethod(&method, &arguments, &handler) },
        Some(session) => web.cast::<ICoreWebView2_11>().and_then(|web| unsafe {
            web.CallDevToolsProtocolMethodForSession(
                &HSTRING::from(session),
                &method,
                &arguments,
                &handler,
            )
        }),
    };
    if asked.is_err()
        && let Some(done) = slot.borrow_mut().take()
    {
        done(None);
    }
}

fn when_read(script: &str, top_only: bool) -> String {
    let stop = if top_only {
        "if (window !== window.top) return;"
    } else {
        ""
    };
    format!(
        "(() => {{ {stop} const run = () => {{ {script}\n }}; if (document.readyState === \"loading\") addEventListener(\"DOMContentLoaded\", run, {{ once: true }}); else run(); }})();"
    )
}

static ISOLATED: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    [
        SHIM.to_owned(),
        KEYS_SCRIPT.to_owned(),
        WORLD_SCRIPT.clone(),
        format!("if (window === window.top) {{ {NOTIFY_WORLD_SCRIPT}\n }}"),
        when_read(LOGINS_SCRIPT, true),
        when_read(AUTOFILL_SCRIPT, false),
    ]
    .join("\n;")
});

static MAIN: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    [
        MAIN_WORLD_SCRIPT.to_owned(),
        PAGE_MEDIA_SCRIPT.clone(),
        format!("if (window === window.top) {{ {NOTIFY_PAGE_SCRIPT}\n }}"),
    ]
    .join("\n;")
});

pub(super) fn connect(
    page: &Rc<Page>,
    web: &ICoreWebView2,
    ready: impl FnOnce() + 'static,
) -> windows::core::Result<()> {
    let me = Rc::downgrade(page);
    listen(web, "Runtime.bindingCalled", move |session, event| {
        if let Some(page) = me.upgrade().filter(|page| !page.closed.get()) {
            page.posted(session, &event);
        }
    })?;
    let me = Rc::downgrade(page);
    listen(
        web,
        "Security.visibleSecurityStateChanged",
        move |session, event| {
            if let Some(page) = me
                .upgrade()
                .filter(|page| session.is_none() && !page.closed.get())
            {
                page.security_changed(&event);
            }
        },
    )?;
    ask(web, None, "Security.enable", &json!({}), |_| {});
    let source = web.clone();
    let me = Rc::downgrade(page);
    listen(web, "Target.attachedToTarget", move |_, event| {
        let Some(session) = event.get("sessionId").and_then(Value::as_str) else {
            return;
        };
        let (web, child) = (source.clone(), session.to_owned());
        let quiet = me.upgrade().is_some_and(|page| page.quiet.get());
        prepare(&source, Some(session.to_owned()), move || {
            if quiet {
                let source = json!({ "source": QUIET });
                ask(&web, Some(&child), NEW_DOCUMENT, &source, |_| {});
            }
            ask(
                &web,
                Some(&child),
                "Runtime.runIfWaitingForDebugger",
                &json!({}),
                |_| {},
            );
        });
    })?;
    prepare(web, None, ready);
    Ok(())
}

const NEW_DOCUMENT: &str = "Page.addScriptToEvaluateOnNewDocument";

pub(super) fn keep_quiet(page: &Rc<Page>, web: &ICoreWebView2, quiet: bool) {
    if page.quiet.replace(quiet) == quiet {
        return;
    }
    let forget = |web: &ICoreWebView2, script: String| {
        let script = json!({ "identifier": script });
        let method = "Page.removeScriptToEvaluateOnNewDocument";
        ask(web, None, method, &script, |_| {});
    };
    if !quiet {
        if let Some(script) = page.quiet_script.take() {
            forget(web, script);
        }
        return;
    }
    let (me, source) = (Rc::downgrade(page), web.clone());
    ask(
        web,
        None,
        NEW_DOCUMENT,
        &json!({ "source": QUIET }),
        move |added| {
            let Some(script) = added
                .as_ref()
                .and_then(|added| added.get("identifier")?.as_str())
                .map(str::to_owned)
            else {
                return;
            };
            let wanted = me.upgrade().filter(|page| page.quiet.get());
            let extra = match wanted {
                Some(page) => page.quiet_script.replace(Some(script)),
                None => Some(script),
            };
            if let Some(extra) = extra {
                forget(&source, extra);
            }
        },
    );
}

pub(super) fn quiet_now(tab: &TabId) {
    tell_every_frame(tab, QUIET);
}

fn listen(
    web: &ICoreWebView2,
    event: &str,
    heard: impl Fn(Session, Value) + 'static,
) -> windows::core::Result<()> {
    let mut token = 0i64;
    unsafe {
        let receiver = web.GetDevToolsProtocolEventReceiver(&HSTRING::from(event))?;
        receiver.add_DevToolsProtocolEventReceived(
            &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let body = text(|out| args.ParameterObjectAsJson(out));
                let session = args
                    .cast::<ICoreWebView2DevToolsProtocolEventReceivedEventArgs2>()
                    .map(|args| text(|out| args.SessionId(out)))
                    .unwrap_or_default();
                if let Ok(event) = serde_json::from_str(&body) {
                    heard(Some(session).filter(|id| !id.is_empty()), event);
                }
                Ok(())
            })),
            &mut token,
        )
    }
}

fn prepare(web: &ICoreWebView2, session: Session, ready: impl FnOnce() + 'static) {
    let session = session.as_deref();
    let quiet = |method: &str, arguments: Value| ask(web, session, method, &arguments, |_| {});
    quiet("Page.enable", json!({}));
    quiet("Runtime.enable", json!({}));
    quiet(
        "Runtime.addBinding",
        json!({ "name": BINDING, "executionContextName": WORLD }),
    );
    quiet(
        "Target.setAutoAttach",
        json!({
            "autoAttach": true,
            "waitForDebuggerOnStart": true,
            "flatten": true,
            "filter": [{ "type": "iframe", "exclude": false }],
        }),
    );
    quiet(
        "Page.addScriptToEvaluateOnNewDocument",
        json!({ "source": MAIN.as_str(), "runImmediately": true }),
    );
    ask(
        web,
        session,
        "Page.addScriptToEvaluateOnNewDocument",
        &json!({ "source": ISOLATED.as_str(), "worldName": WORLD, "runImmediately": true }),
        move |_| ready(),
    );
}

fn note_frame(tab: &TabId, key: String, frame: Frame) {
    if key.is_empty() {
        return;
    }
    let evicted = ORDER.with_borrow_mut(|order| order.note(tab, &key));
    FRAMES.with_borrow_mut(|frames| {
        frames.insert((tab.clone(), key), frame);
        if let Some(evicted) = evicted {
            frames.remove(&(tab.clone(), evicted));
            ardia_telemetry::counts::count("webkit_frame_records_evicted");
        }
    });
}

fn frame_of(tab: &TabId, key: &str) -> Option<Frame> {
    FRAMES.with_borrow(|frames| frames.get(&(tab.clone(), key.to_owned())).cloned())
}

pub fn forget_frames(tab: &TabId) {
    FRAMES.with_borrow_mut(|frames| frames.retain(|(owner, _), _| owner != tab));
    ORDER.with_borrow_mut(|order| order.forget(tab));
}

pub(crate) fn frame_is_main(tab: &TabId, key: &str) -> bool {
    key.is_empty() || frame_of(tab, key).is_some_and(|frame| frame.main)
}

pub fn frame_is_secure(tab: &TabId, key: &str) -> bool {
    frame_of(tab, key).is_some_and(|frame| frame.secure)
}

impl Page {
    fn posted(&self, session: Session, event: &Value) {
        if event.get("name").and_then(Value::as_str) != Some(BINDING) {
            return;
        }
        let Some(payload) = event
            .get("payload")
            .and_then(Value::as_str)
            .filter(|payload| payload.len() <= MAX_MESSAGE)
        else {
            return;
        };
        let (Some(context), Ok(message)) = (
            event.get("executionContextId").and_then(Value::as_i64),
            serde_json::from_str::<Value>(payload),
        ) else {
            return;
        };
        let main = session.is_none() && message.get("top").and_then(Value::as_bool) == Some(true);
        let origin = message
            .get("origin")
            .and_then(Value::as_str)
            .and_then(crate::services::url_origin);
        let Some((kind, data, frame)) = message.get("body").and_then(parse_body) else {
            return;
        };
        let autofill = message.get("to").and_then(Value::as_str) == Some(AUTOFILL_HANDLER);
        if !autofill && self.took(&kind, &data, main) {
            return;
        }
        if !autofill && !OWNED_KINDS.contains(&kind.as_str()) {
            return;
        }
        log::debug!(
            "a page in Edge reports {kind} {}, main frame {main}",
            data.get("event").and_then(Value::as_str).unwrap_or("")
        );
        let Some(tab) = self.tab.borrow().clone() else {
            return;
        };
        let key = if autofill {
            data.get("token")
                .and_then(Value::as_str)
                .map(|token| format!("autofill:{token}"))
                .unwrap_or_default()
        } else {
            frame.clone()
        };
        note_frame(
            &tab,
            key,
            Frame {
                session,
                context,
                main,
                secure: origin
                    .as_deref()
                    .is_some_and(|origin| origin.starts_with("https://")),
            },
        );
        self.emit(WebKitEvent::Message(PageMessage {
            kind,
            data,
            frame,
            main_frame: main,
            origin,
            autofill,
            page_url: Some(self.source()).filter(|url| !url.is_empty()),
        }));
    }
}

fn value_of(reply: Option<Value>) -> Option<Value> {
    let reply = reply?;
    if reply.get("exceptionDetails").is_some() {
        return None;
    }
    reply
        .pointer("/result/value")
        .filter(|value| value.is_string() || value.is_number() || value.is_boolean())
        .cloned()
}

fn evaluate_in(
    web: &ICoreWebView2,
    session: Option<&str>,
    context: i64,
    code: &str,
    done: impl FnOnce(Option<Value>) + 'static,
) {
    ask(
        web,
        session,
        "Runtime.evaluate",
        &json!({
            "expression": code,
            "contextId": context,
            "awaitPromise": true,
            "returnByValue": true,
            "userGesture": true,
        }),
        move |reply| done(value_of(reply)),
    );
}

pub(super) fn evaluate_main(
    web: &ICoreWebView2,
    code: String,
    done: impl FnOnce(Option<Value>) + 'static,
) {
    let tree = web.clone();
    ask(web, None, "Page.getFrameTree", &json!({}), move |reply| {
        let frame = reply.and_then(|reply| {
            reply
                .pointer("/frameTree/frame/id")?
                .as_str()
                .map(str::to_owned)
        });
        let Some(frame) = frame else {
            return done(None);
        };
        let world = tree.clone();
        ask(
            &tree,
            None,
            "Page.createIsolatedWorld",
            &json!({ "frameId": frame, "worldName": WORLD }),
            move |made| match made.and_then(|made| made.get("executionContextId")?.as_i64()) {
                Some(context) => evaluate_in(&world, None, context, &code, done),
                None => done(None),
            },
        );
    });
}

pub(super) fn tell_every_frame(tab: &TabId, code: &str) {
    let Some((_, live)) = super::live_of(tab) else {
        return;
    };
    evaluate_main(&live.web, code.to_owned(), |_| {});
    let frames: Vec<Frame> = FRAMES.with_borrow(|frames| {
        frames
            .iter()
            .filter(|((owner, _), frame)| owner == tab && !frame.main)
            .map(|(_, frame)| frame.clone())
            .collect()
    });
    for frame in frames {
        evaluate_in(
            &live.web,
            frame.session.as_deref(),
            frame.context,
            code,
            |_| {},
        );
    }
}

pub(crate) fn run(
    tab: &TabId,
    frame: Option<&str>,
    code: &str,
    done: Option<Box<dyn FnOnce(Option<Value>)>>,
) {
    let carried = crate::counted::carried();
    let done = move |value| {
        let _counting = carried.enter();
        if let Some(done) = done {
            done(value);
        }
    };
    let Some((_, live)) = super::live_of(tab) else {
        return done(None);
    };
    let Some(key) = frame.filter(|frame| !frame.is_empty()) else {
        return evaluate_main(&live.web, code.to_owned(), done);
    };
    match frame_of(tab, key) {
        Some(frame) if frame.main => evaluate_main(&live.web, code.to_owned(), done),
        Some(frame) => evaluate_in(
            &live.web,
            frame.session.as_deref(),
            frame.context,
            code,
            done,
        ),
        None => {
            ardia_telemetry::counts::count("webkit_frame_commands_dropped");
            done(None);
        }
    }
}
