use std::cell::RefCell;
use std::collections::BTreeMap;

use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::NSString;
use objc2_web_kit::{
    WKContentWorld, WKFrameInfo, WKScriptMessage, WKScriptMessageHandlerWithReply,
    WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
};
use serde_json::Value;

use crate::answer::Answer;
use crate::plugin_bridge::FRAME_HANDLER;
use crate::plugin_bridge::WebKitScript;
use crate::plugin_bridge::{
    self as webkit_bridge, Answer as Outcome, Fence, FrameBook, HANDLER_NAME, Inbound, MAX_PENDING,
    STOPPED, WebKitPlan, admits, subframe_styles, tracks_frames, world_name,
};

type Reply = Answer<Result<String, String>>;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ArdiaGpuiPluginScriptBridge"]
    pub struct Handler;

    unsafe impl NSObjectProtocol for Handler {}

    unsafe impl WKScriptMessageHandlerWithReply for Handler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:replyHandler:))]
        unsafe fn received(
            &self,
            _controller: &WKUserContentController,
            message: &WKScriptMessage,
            reply: &block2::DynBlock<dyn Fn(*mut AnyObject, *mut NSString)>,
        ) {
            received(message, reply);
        }
    }
);

impl Handler {
    fn create(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

struct Controller {
    weak: Weak<WKUserContentController>,
    private: bool,
    bridged: Vec<String>,
    framed: Vec<String>,
}

#[derive(Clone)]
struct Frame {
    web: Weak<WKWebView>,
    info: Retained<WKFrameInfo>,
}

struct Owner {
    scripts: Vec<Retained<WKUserScript>>,
    styles: Vec<WebKitScript>,
    allow_private: bool,
    inbound: Option<Inbound>,
    frames: bool,
    bridge_frames: Vec<crate::plugin_bridge::Rule>,
}

#[derive(Default)]
struct Registry {
    controllers: Vec<Controller>,
    views: Vec<Weak<WKWebView>>,
    owners: BTreeMap<String, Owner>,
    frames: FrameBook<Frame>,
    fence: Fence,
    pending: BTreeMap<u64, (String, Reply)>,
    next: u64,
    handler: Option<Retained<Handler>>,
}

thread_local! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

fn world(mtm: MainThreadMarker, owner: &str) -> Retained<WKContentWorld> {
    unsafe { WKContentWorld::worldWithName(&NSString::from_str(&world_name(owner)), mtm) }
}

fn made(mtm: MainThreadMarker, owner: &str, script: &WebKitScript) -> Retained<WKUserScript> {
    let world = if script.main_world {
        unsafe { WKContentWorld::pageWorld(mtm) }
    } else {
        world(mtm, owner)
    };
    let time = if script.at_start {
        WKUserScriptInjectionTime::AtDocumentStart
    } else {
        WKUserScriptInjectionTime::AtDocumentEnd
    };
    unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &NSString::from_str(&script.source),
            time,
            !script.all_frames,
            &world,
        )
    }
}

fn reinstall(
    controller: &WKUserContentController,
    gone: &[Retained<WKUserScript>],
    added: &[Retained<WKUserScript>],
) {
    let current = unsafe { controller.userScripts() };
    let kept: Vec<Retained<WKUserScript>> = current
        .iter()
        .filter(|script| {
            !gone
                .iter()
                .any(|old| Retained::as_ptr(old) == Retained::as_ptr(script))
        })
        .collect();
    unsafe { controller.removeAllUserScripts() };
    for script in kept.iter().chain(added) {
        unsafe { controller.addUserScript(script) };
    }
}

fn bridge_on(
    controller: &WKUserContentController,
    handler: &Handler,
    mtm: MainThreadMarker,
    owner: &str,
) {
    unsafe {
        controller.addScriptMessageHandlerWithReply_contentWorld_name(
            ProtocolObject::from_ref(handler),
            &world(mtm, owner),
            &NSString::from_str(HANDLER_NAME),
        )
    };
}

fn bridge_off(controller: &WKUserContentController, mtm: MainThreadMarker, owner: &str) {
    unsafe {
        controller.removeScriptMessageHandlerForName_contentWorld(
            &NSString::from_str(HANDLER_NAME),
            &world(mtm, owner),
        )
    };
}

fn frames_on(
    controller: &WKUserContentController,
    handler: &Handler,
    mtm: MainThreadMarker,
    owner: &str,
) {
    unsafe {
        controller.addScriptMessageHandlerWithReply_contentWorld_name(
            ProtocolObject::from_ref(handler),
            &world(mtm, owner),
            &NSString::from_str(FRAME_HANDLER),
        )
    };
}

fn frames_off(controller: &WKUserContentController, mtm: MainThreadMarker, owner: &str) {
    unsafe {
        controller.removeScriptMessageHandlerForName_contentWorld(
            &NSString::from_str(FRAME_HANDLER),
            &world(mtm, owner),
        )
    };
}

fn wants_frames(entry: &Owner) -> bool {
    entry.frames
}

fn alive(frame: &Frame) -> bool {
    frame.web.load().is_some()
}

pub fn attach(controller: &WKUserContentController, private: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        registry
            .controllers
            .retain(|known| known.weak.load().is_some());
        if registry
            .controllers
            .iter()
            .any(|known| known.weak.load().is_some_and(|known| &*known == controller))
        {
            return;
        }
        let mut bridged = Vec::new();
        let mut framed = Vec::new();
        let handler = registry.handler.clone();
        for (owner, entry) in &registry.owners {
            if !admits(private, entry.allow_private) {
                continue;
            }
            for script in &entry.scripts {
                unsafe { controller.addUserScript(script) };
            }
            if let (Some(_), Some(handler)) = (&entry.inbound, &handler) {
                bridge_on(controller, handler, mtm, owner);
                bridged.push(owner.clone());
            }
            if let (true, Some(handler)) = (wants_frames(entry), &handler) {
                frames_on(controller, handler, mtm, owner);
                framed.push(owner.clone());
            }
        }
        registry.controllers.push(Controller {
            weak: Weak::from(controller),
            private,
            bridged,
            framed,
        });
    });
}

pub fn attach_view(web: &WKWebView) {
    REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        registry.views.retain(|known| known.load().is_some());
        if !registry
            .views
            .iter()
            .any(|known| known.load().is_some_and(|known| &*known == web))
        {
            registry.views.push(Weak::from(web));
        }
    });
}

fn live_views(registry: &Registry, allow_private: bool) -> Vec<(Retained<WKWebView>, bool)> {
    registry
        .views
        .iter()
        .filter_map(Weak::load)
        .filter_map(|web| {
            let controller = unsafe { web.configuration().userContentController() };
            let private = registry
                .controllers
                .iter()
                .find(|known| known.weak.load().is_some_and(|known| known == controller))?
                .private;
            Some((web, admits(private, allow_private)))
        })
        .collect()
}

fn evaluate(
    mtm: MainThreadMarker,
    web: &WKWebView,
    frame: Option<&WKFrameInfo>,
    owner: &str,
    js: &str,
) {
    unsafe {
        web.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            &NSString::from_str(js),
            frame,
            &world(mtm, owner),
            None,
        )
    };
}

fn live_frames(
    registry: &mut Registry,
    owner: &str,
    bridged: bool,
) -> Vec<(Retained<WKWebView>, Retained<WKFrameInfo>)> {
    match bridged {
        true => registry.frames.bridged(owner, alive),
        false => registry.frames.live(owner, alive),
    }
    .into_iter()
    .filter_map(|frame| Some((frame.web.load()?, frame.info)))
    .collect()
}

fn note_frame(message: &WKScriptMessage, owner: &str, signal: &str) {
    let info = unsafe { message.frameInfo() };
    if unsafe { info.isMainFrame() } {
        return;
    }
    let Some(web) = (unsafe { info.webView() }) else {
        return;
    };
    let href = unsafe { info.request() }
        .URL()
        .and_then(|url| url.absoluteString())
        .map(|href| href.to_string())
        .unwrap_or_default();
    REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let Some(entry) = registry
            .owners
            .get(owner)
            .filter(|entry| wants_frames(entry))
        else {
            return;
        };
        let rules = entry.inbound.as_ref().map(|_| entry.bridge_frames.clone());
        let frame = Frame {
            web: Weak::from(&*web),
            info,
        };
        let rules = rules.as_deref();
        registry
            .frames
            .register(owner, frame, signal, rules, &href, alive);
    });
}

pub fn set(owner: &str, plan: WebKitPlan) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let added: Vec<Retained<WKUserScript>> = plan
        .scripts
        .iter()
        .map(|script| made(mtm, owner, script))
        .collect();
    let styles: Vec<WebKitScript> = plan
        .scripts
        .iter()
        .filter(|script| script.style)
        .cloned()
        .collect();
    let cleared = plan.is_cleared();
    let framing = !cleared && tracks_frames(&plan.scripts);
    let admitted_plan = REGISTRY.with(|registry| {
        registry
            .borrow_mut()
            .fence
            .admit(owner, plan.generation, cleared)
    });
    if !admitted_plan {
        return;
    }
    let (dropped, restyle, subframes) = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let old = if cleared {
            registry.owners.remove(owner)
        } else {
            registry.owners.insert(
                owner.to_owned(),
                Owner {
                    scripts: added.clone(),
                    styles: styles.clone(),
                    allow_private: plan.allow_private,
                    inbound: plan.inbound.clone(),
                    frames: framing,
                    bridge_frames: plan.bridge_frames.clone(),
                },
            )
        };
        let had_styles = old.as_ref().is_some_and(|old| !old.styles.is_empty());
        let gone = old.map(|old| old.scripts).unwrap_or_default();
        let handler = match plan.inbound.is_some() || framing {
            true => Some(
                registry
                    .handler
                    .get_or_insert_with(|| Handler::create(mtm))
                    .clone(),
            ),
            false => None,
        };
        let bridging = plan.inbound.is_some();
        registry
            .controllers
            .retain(|known| known.weak.load().is_some());
        for entry in &mut registry.controllers {
            let Some(controller) = entry.weak.load() else {
                continue;
            };
            let admitted = !cleared && admits(entry.private, plan.allow_private);
            reinstall(&controller, &gone, if admitted { &added } else { &[] });
            let has = entry.bridged.iter().any(|known| known == owner);
            match (handler.as_ref().filter(|_| bridging), admitted, has) {
                (Some(handler), true, false) => {
                    bridge_on(&controller, handler, mtm, owner);
                    entry.bridged.push(owner.to_owned());
                }
                (None, _, true) | (_, false, true) => {
                    bridge_off(&controller, mtm, owner);
                    entry.bridged.retain(|known| known != owner);
                }
                _ => {}
            }
            let framed = entry.framed.iter().any(|known| known == owner);
            match (handler.as_ref().filter(|_| framing), admitted, framed) {
                (Some(handler), true, false) => {
                    frames_on(&controller, handler, mtm, owner);
                    entry.framed.push(owner.to_owned());
                }
                (None, _, true) | (_, false, true) => {
                    frames_off(&controller, mtm, owner);
                    entry.framed.retain(|known| known != owner);
                }
                _ => {}
            }
        }
        let dropped: Vec<Reply> = if !bridging {
            let ids: Vec<u64> = registry
                .pending
                .iter()
                .filter(|(_, (known, _))| known == owner)
                .map(|(id, _)| *id)
                .collect();
            ids.iter()
                .filter_map(|id| registry.pending.remove(id))
                .map(|(_, reply)| reply)
                .collect()
        } else {
            Vec::new()
        };
        let restyling = had_styles || !styles.is_empty();
        let restyle = if restyling {
            live_views(&registry, plan.allow_private)
        } else {
            Vec::new()
        };
        let subframes = if restyling {
            live_frames(&mut registry, owner, false)
        } else {
            Vec::new()
        };
        registry.frames.keep(owner, framing);
        (dropped, restyle, subframes)
    });
    drop(dropped);
    let nested = subframe_styles(&styles);
    for (web, admitted) in &restyle {
        let shown: &[WebKitScript] = if *admitted && !cleared { &styles } else { &[] };
        evaluate(
            mtm,
            web,
            None,
            owner,
            &webkit_bridge::style_sync_js(owner, shown),
        );
    }
    for (web, frame) in subframes {
        let admitted = restyle
            .iter()
            .find(|(known, _)| *known == web)
            .is_some_and(|(_, admitted)| *admitted);
        let shown: &[WebKitScript] = if admitted && !cleared { &nested } else { &[] };
        evaluate(
            mtm,
            &web,
            Some(&frame),
            owner,
            &webkit_bridge::style_sync_js(owner, shown),
        );
    }
}

fn give(
    reply: &block2::DynBlock<dyn Fn(*mut AnyObject, *mut NSString)>,
    outcome: Result<String, String>,
) {
    match outcome {
        Ok(text) => {
            let text = NSString::from_str(&text);
            reply.call((
                Retained::as_ptr(&text) as *mut AnyObject,
                std::ptr::null_mut(),
            ));
        }
        Err(problem) => {
            let problem = NSString::from_str(&problem);
            reply.call((
                std::ptr::null_mut(),
                Retained::as_ptr(&problem) as *mut NSString,
            ));
        }
    }
}

fn received(
    message: &WKScriptMessage,
    reply: &block2::DynBlock<dyn Fn(*mut AnyObject, *mut NSString)>,
) {
    let name = unsafe { message.world().name() }
        .map(|name| name.to_string())
        .unwrap_or_default();
    let body = unsafe { message.body() };
    let text = body.downcast_ref::<NSString>().map(|text| text.to_string());
    if unsafe { message.name() }.to_string() == FRAME_HANDLER {
        if let Some(owner) = webkit_bridge::owner_of_world(&name) {
            note_frame(message, owner, text.as_deref().unwrap_or_default());
        }
        return give(reply, Ok("null".into()));
    }
    let Some(owner) = webkit_bridge::owner_of_world(&name).map(str::to_owned) else {
        return give(reply, Err("this world has no plugin bridge".into()));
    };
    let frame = match text.as_deref().map(webkit_bridge::page_frame) {
        Some(Ok(frame)) => frame,
        Some(Err(problem)) => return give(reply, Err(problem)),
        None => return give(reply, Err("a bridge message must be text".into())),
    };
    let kept = reply.copy();
    let routed = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let inbound = registry
            .owners
            .get(&owner)
            .and_then(|entry| entry.inbound.clone())
            .ok_or_else(|| STOPPED.to_owned())?;
        if !frame.request {
            return Ok((inbound, None));
        }
        let waiting = registry
            .pending
            .values()
            .filter(|(known, _)| *known == owner)
            .count();
        if waiting >= MAX_PENDING {
            return Err(format!(
                "at most {MAX_PENDING} requests can wait for the plugin"
            ));
        }
        registry.next += 1;
        let id = registry.next;
        let answer = Answer::new(Err(STOPPED.to_owned()), move |outcome| give(&kept, outcome));
        registry.pending.insert(id, (owner.clone(), answer));
        Ok((inbound, Some(id)))
    });
    match routed {
        Err(problem) => give(reply, Err(problem)),
        Ok((inbound, None)) => {
            inbound(frame.to_bridge(None));
            give(reply, Ok("null".into()));
        }
        Ok((inbound, Some(id))) => inbound(frame.to_bridge(Some(id))),
    }
}

pub fn bridge_frame(owner: &str, frame: &Value) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if let Some((id, outcome)) = webkit_bridge::response_of(frame) {
        let waiting = REGISTRY.with(|registry| {
            let mut registry = registry.borrow_mut();
            let ours = registry
                .pending
                .get(&id)
                .is_some_and(|(known, _)| known == owner);
            ours.then(|| registry.pending.remove(&id))
                .flatten()
                .map(|(_, reply)| reply)
        });
        if let Some(waiting) = waiting {
            waiting.give(match outcome {
                Outcome::Ok(text) => Ok(text),
                Outcome::Err(problem) => Err(problem),
            });
        }
        return;
    }
    if frame.get("type").and_then(Value::as_str) != Some("message") {
        return;
    }
    let targets = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let allow_private = match registry.owners.get(owner) {
            Some(entry) if entry.inbound.is_some() => entry.allow_private,
            _ => return Vec::new(),
        };
        let views = live_views(&registry, allow_private);
        let frames = live_frames(&mut registry, owner, true);
        webkit_bridge::message_targets(&views, &frames)
    });
    let js = webkit_bridge::deliver_js(frame);
    for (web, subframe) in targets {
        evaluate(mtm, &web, subframe.as_deref(), owner, &js);
    }
}
