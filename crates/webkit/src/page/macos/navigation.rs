use super::super::is_middle_button;
use super::*;
use crate::permissions::{PERMISSION_DENY, PERMISSION_GRANT, PERMISSION_PROMPT};

pub(super) fn middle_pressed(action: &WKNavigationAction) -> bool {
    is_middle_button(unsafe { action.buttonNumber() })
}

impl PageDelegate {
    pub(super) fn finish_site_data_navigation(&self, navigation: Option<&WKNavigation>) -> bool {
        let mut current = self.ivars().site_data_navigation.borrow_mut();
        let matches = current
            .as_deref()
            .zip(navigation)
            .is_some_and(|(current, finished)| std::ptr::eq(current, finished));
        if matches {
            current.take();
        }
        matches
    }

    pub(super) fn open_window(
        &self,
        _web: &WKWebView,
        configuration: &WKWebViewConfiguration,
        action: &WKNavigationAction,
        features: &WKWindowFeatures,
    ) -> Option<Retained<WKWebView>> {
        let flags = unsafe { action.modifierFlags() };
        let sized = unsafe { features.width().is_some() || features.height().is_some() };
        let chosen = disposition(
            flags.contains(NSEventModifierFlags::Command),
            flags.contains(NSEventModifierFlags::Shift),
            middle_pressed(action),
            sized,
        );
        let url = unsafe { action.request() }
            .URL()
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
            .unwrap_or_default();
        if popup_blocked(chosen, user_initiated(action)) && !popups_allowed(self, _web) {
            block_popup(self, _web, url, chosen == Disposition::Background);
            return None;
        }
        self.spawn_popup(configuration, url, chosen, click_of(action, chosen))
    }

    fn spawn_popup(
        &self,
        configuration: &WKWebViewConfiguration,
        url: String,
        chosen: Disposition,
        click: Option<crate::NewTabClick>,
    ) -> Option<Retained<WKWebView>> {
        let mtm = MainThreadMarker::new()?;
        let profile = self.ivars().profile.borrow().clone();
        let (held, web) = hold_popup(mtm, configuration, &profile)?;
        self.emit(WebKitEvent::OpenPopup {
            held,
            url,
            background: chosen == Disposition::Background,
            click,
        });
        Some(web)
    }

    pub(super) fn open_window_later(
        &self,
        web: &WKWebView,
        configuration: &WKWebViewConfiguration,
        action: &WKNavigationAction,
        features: &WKWindowFeatures,
        handler: RcBlock<dyn Fn(*mut WKWebView)>,
    ) {
        let reply = crate::answer::Answer::new(None, move |made: Option<Retained<WKWebView>>| {
            let pointer = made
                .as_ref()
                .map_or(std::ptr::null_mut(), |web| Retained::as_ptr(web).cast_mut());
            handler.call((pointer,));
        });
        let flags = unsafe { action.modifierFlags() };
        let sized = unsafe { features.width().is_some() || features.height().is_some() };
        let chosen = disposition(
            flags.contains(NSEventModifierFlags::Command),
            flags.contains(NSEventModifierFlags::Shift),
            middle_pressed(action),
            sized,
        );
        let url = unsafe { action.request() }
            .URL()
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
            .unwrap_or_default();
        if !popup_blocked(chosen, user_initiated(action)) {
            let click = click_of(action, chosen);
            return reply.give(self.spawn_popup(configuration, url, chosen, click));
        }
        let Some(origin) = popup_origin(web) else {
            block_popup(self, web, url, chosen == Disposition::Background);
            return reply.give(None);
        };
        let Some(coordinator) = crate::host::coordinator() else {
            if popups_allowed(self, web) {
                return reply.give(self.spawn_popup(configuration, url, chosen, None));
            }
            block_popup(self, web, url, chosen == Disposition::Background);
            return reply.give(None);
        };
        let profile = self.ivars().profile.borrow().clone();
        let id = NEXT_HELD.with(|next| {
            next.set(next.get() + 1);
            next.get()
        });
        DECIDING.with(|deciding| {
            deciding.borrow_mut().insert(
                id,
                PopupDecision {
                    delegate: self.retain(),
                    web: web.retain(),
                    configuration: configuration.retain(),
                    url,
                    chosen,
                    answer: reply,
                },
            )
        });
        coordinator.load_answers(
            profile.clone(),
            origin.clone(),
            Box::new(move || finish_popup_decision(id, &profile, &origin)),
        );
    }
}

pub(super) fn answer_popup_decisions_of(delegate: &PageDelegate) {
    let pending: Vec<PopupDecision> = DECIDING.with(|deciding| {
        let mut deciding = deciding.borrow_mut();
        let ids: Vec<u64> = deciding
            .iter()
            .filter(|(_, decision)| std::ptr::eq(&*decision.delegate, delegate))
            .map(|(id, _)| *id)
            .collect();
        ids.iter().filter_map(|id| deciding.remove(id)).collect()
    });
    for decision in pending {
        decision.answer.give(None);
    }
}

pub fn popup_decisions_waiting() -> usize {
    DECIDING.with(|deciding| deciding.borrow().len())
}

fn finish_popup_decision(id: u64, profile: &str, origin: &str) {
    let Some(decision) = DECIDING.with(|deciding| deciding.borrow_mut().remove(&id)) else {
        return;
    };
    let live = PAGES.with(|pages| {
        pages.borrow().values().any(|page| {
            Retained::as_ptr(&page.web) == Retained::as_ptr(&decision.web)
                && Retained::as_ptr(&page.delegate) == Retained::as_ptr(&decision.delegate)
        })
    });
    let made = if !live {
        None
    } else if crate::site_answers::answer(profile, origin, crate::site_answers::POPUPS)
        == Some(true)
    {
        decision
            .delegate
            .spawn_popup(&decision.configuration, decision.url, decision.chosen, None)
    } else {
        block_popup(
            &decision.delegate,
            &decision.web,
            decision.url,
            decision.chosen == Disposition::Background,
        );
        None
    };
    decision.answer.give(made);
}

pub(super) fn decide_navigation(
    delegate: &PageDelegate,
    web: &WKWebView,
    action: &WKNavigationAction,
    preferences: &WKWebpagePreferences,
    handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy, NonNull<WKWebpagePreferences>)>,
) {
    if refuse_stopped_load(delegate, action) {
        if let Some(url) = main_frame_url(action) {
            sent_by_browser(delegate, &url);
        }
        handler.call((WKNavigationActionPolicy::Cancel, NonNull::from(preferences)));
        if still_loading(web) {
            stop_load(delegate, web);
        }
        return;
    }
    let url = main_frame_url(action);
    let steps = unsafe { action.navigationType() } == WKNavigationType::BackForward;
    if steps && url.is_some() && strays_from_shown(delegate, web) {
        handler.call((WKNavigationActionPolicy::Cancel, NonNull::from(preferences)));
        return queue_delegate_step(delegate, Step::RepeatLost);
    }
    let step = if steps {
        note_history_step(delegate, action)
    } else {
        if url.is_some() {
            delegate.ivars().lost_step.borrow_mut().ended();
        }
        None
    };
    let bound = delegate.ivars().tab.borrow().is_some();
    let url = match url {
        Some(url) if parks_until_adopted(&url, bound) => {
            delegate
                .ivars()
                .held_decisions
                .borrow_mut()
                .push(HeldDecision {
                    action: action.retain(),
                    preferences: preferences.retain(),
                    handler: Some(handler.copy()),
                });
            return;
        }
        other => other,
    };
    let policy = delegate.policy_for(web, action, preferences);
    let Some(url) = url.filter(|_| policy == WKNavigationActionPolicy::Allow) else {
        handler.call((policy, NonNull::from(preferences)));
        return;
    };
    let owner = delegate
        .ivars()
        .tab
        .borrow()
        .clone()
        .map(|tab| crate::site_gate::Owner {
            tab,
            generation: delegate.ivars().generation.get(),
        });
    let current = unsafe { web.backForwardList().currentItem() }
        .and_then(|item| unsafe { item.URL() }.absoluteString())
        .map(|s| s.to_string());
    let block = handler.copy();
    let kept = preferences.retain();
    let answer = crate::answer::Answer::new(WKNavigationActionPolicy::Cancel, move |policy| {
        block.call((policy, NonNull::from(&*kept)))
    });
    let profile = delegate.ivars().profile.borrow().clone();
    if crate::site_gate::gate_origin(&profile, &url, current.as_deref()).is_some() {
        delegate.ivars().site_data_navigation.take();
    }
    let allow_now = !waits_for_rules(&url) || sent_by_browser(delegate, &url);
    let reloads = unsafe { action.navigationType() } == WKNavigationType::Reload;
    let stays = moves_within_page(&url, current.as_deref(), reloads, sends(action));
    let settle = settle_page_decision(
        PageDecision {
            web: Weak::from_retained(&web.retain()),
            preferences: preferences.retain(),
            profile,
            loads: !steps && !stays,
            url,
            current,
            owner,
            step,
        },
        answer,
    );
    if allow_now {
        settle(FirstLoadOutcome::Loaded);
    } else {
        queue_page_decision(delegate, settle);
    }
}

struct PageDecision {
    web: Weak<WKWebView>,
    preferences: Retained<WKWebpagePreferences>,
    profile: String,
    url: String,
    current: Option<String>,
    owner: Option<crate::site_gate::Owner>,
    loads: bool,
    step: Option<Retained<WKNavigation>>,
}

fn settle_page_decision(
    decision: PageDecision,
    answer: crate::answer::Answer<WKNavigationActionPolicy>,
) -> PageHold {
    Box::new(move |outcome| {
        note_page_decision(outcome);
        let web = decision.web.load();
        let (FirstLoadOutcome::Loaded, Some(web)) = (outcome, web) else {
            return answer.give(WKNavigationActionPolicy::Cancel);
        };
        let PageDecision {
            preferences,
            profile,
            url,
            current,
            owner,
            loads,
            step,
            ..
        } = decision;
        let gated = crate::site_gate::gated_host(&url).is_some();
        let gate_url = url.clone();
        let gate_profile = profile.clone();
        let shown = web.clone();
        let decided: Box<dyn FnOnce()> = Box::new(move || {
            let proceed: crate::site_gate::Proceed = Box::new(move || {
                if loads && let Some(delegate) = page_delegate(&shown) {
                    delegate.track_stop(StoppedLoad::allowed);
                }
                answer.give(WKNavigationActionPolicy::Allow);
                note_allowed(&shown, step.as_deref());
            });
            if !gated {
                return proceed();
            }
            if let Err(proceed) =
                crate::site_gate::hold(&gate_profile, &gate_url, current.as_deref(), owner, proceed)
            {
                proceed();
            }
        });
        crate::site_settings::apply(&web, &preferences, &profile, &url, decided);
    })
}

fn note_page_decision(outcome: FirstLoadOutcome) {
    match outcome {
        FirstLoadOutcome::Closed => {
            telemetry::counts::count("webkit_page_navigations_dropped_after_close");
        }
        FirstLoadOutcome::Superseded => {
            telemetry::counts::count("webkit_page_navigations_superseded_while_waiting");
        }
        FirstLoadOutcome::Restored
        | FirstLoadOutcome::RestoreFellBack
        | FirstLoadOutcome::HistoryCleared
        | FirstLoadOutcome::Loaded => {}
    }
}

pub(super) fn answer_permission_query(
    delegate: &PageDelegate,
    name: &NSString,
    origin: &AnyObject,
    handler: RcBlock<dyn Fn(isize)>,
) {
    let (Some(site), Some(coordinator)) = (security_site(origin), crate::host::coordinator())
    else {
        return handler.call((PERMISSION_PROMPT,));
    };
    let profile = delegate.ivars().profile.borrow().clone();
    crate::permissions::answer_query(
        &profile,
        &site,
        &name.to_string(),
        move |decision| handler.call((decision,)),
        |done| coordinator.load_answers(profile.clone(), site.clone(), done),
    );
}

fn security_site(origin: &AnyObject) -> Option<String> {
    unsafe {
        let protocol: Retained<NSString> = msg_send![origin, protocol];
        let host: Retained<NSString> = msg_send![origin, host];
        let port: isize = msg_send![origin, port];
        crate::permissions::site_of(&protocol.to_string(), &host.to_string(), port)
    }
}

pub(super) fn ask_capture(
    delegate: &PageDelegate,
    origin: &AnyObject,
    kinds: Vec<String>,
    handler: RcBlock<dyn Fn(isize)>,
) {
    let tab = delegate.ivars().tab.borrow().clone();
    let (Some(tab), Some(site)) = (tab, security_site(origin)) else {
        handler.call((PERMISSION_DENY,));
        return;
    };
    let profile = delegate.ivars().profile.borrow().clone();
    let answer = crate::answer::Answer::new(false, move |allowed: bool| {
        handler.call((if allowed {
            PERMISSION_GRANT
        } else {
            PERMISSION_DENY
        },));
    });
    crate::permissions::request(
        &tab,
        &profile,
        &site,
        kinds,
        Box::new(move |allowed| answer.give(allowed)),
    );
}

pub(super) fn ask_display(
    delegate: &PageDelegate,
    web: &WKWebView,
    origin: &AnyObject,
    handler: RcBlock<dyn Fn(isize)>,
) {
    let deny = crate::permissions::DISPLAY_DENY;
    let (Some(tab), Some(coordinator)) = (
        delegate.ivars().tab.borrow().clone(),
        crate::host::coordinator(),
    ) else {
        handler.call((deny,));
        return;
    };
    let answer = crate::answer::Answer::new(deny, move |decision| handler.call((decision,)));
    if crate::permissions::hold_display(&tab, Box::new(move |decision| answer.give(decision)))
        .is_err()
    {
        return;
    }
    crate::telemetry::note_webkit_count("screenShareRequest");
    let frame_origin = security_site(origin).unwrap_or_default();
    let page_origin =
        crate::site_settings::origin_of(&current_url(web)).unwrap_or_else(|| frame_origin.clone());
    coordinator.display(tab, page_origin, frame_origin);
}

pub(super) fn drop_capture_requests(tab: &TabId) {
    let mut ids = crate::permissions::drop_tab(tab);
    let asks = crate::host::current()
        .map(|h| h.forget_asks(tab))
        .unwrap_or_default();
    if !asks.is_empty() {
        telemetry::counts::add("webkit_notification_asks_dropped", asks.len() as u64);
    }
    ids.extend(asks);
    if let Some(coordinator) = crate::host::coordinator() {
        let tab = tab.clone();
        coordinator.drop_capture(tab, ids);
    }
}

pub(super) fn responds(web: &WKWebView, selector: Sel) -> bool {
    unsafe { msg_send![web, respondsToSelector: selector] }
}

pub(super) fn background() -> bool {
    std::env::var("ARDIA_BACKGROUND").is_ok_and(|v| !v.is_empty() && v != "0")
}

pub(super) fn held_keys(action: &WKNavigationAction) -> u8 {
    let flags = unsafe { action.modifierFlags() };
    [
        NSEventModifierFlags::Shift,
        NSEventModifierFlags::Option,
        NSEventModifierFlags::Command,
        NSEventModifierFlags::Control,
    ]
    .iter()
    .enumerate()
    .fold(0, |keys, (bit, flag)| {
        keys | (u8::from(flags.contains(*flag)) << bit)
    })
}

fn click_of(action: &WKNavigationAction, chosen: Disposition) -> Option<crate::NewTabClick> {
    if chosen == Disposition::Popup || !user_initiated(action) {
        return None;
    }
    crate::host::coordinator()?.new_tab_click(held_keys(action))
}

pub(super) fn opens_beside(
    delegate: &PageDelegate,
    action: &WKNavigationAction,
    url: &str,
) -> bool {
    let Some(tab) = delegate.ivars().tab.borrow().clone() else {
        return false;
    };
    let main_frame = unsafe { action.sourceFrame() }.is_some_and(|f| unsafe { f.isMainFrame() });
    user_initiated(action)
        && crate::host::coordinator()
            .is_some_and(|app| app.open_link_beside(&tab, url, held_keys(action), main_frame))
}

pub(super) fn user_initiated(action: &WKNavigationAction) -> bool {
    let spi: bool = unsafe { msg_send![action, respondsToSelector: sel!(_isUserInitiated)] };
    if spi {
        unsafe { msg_send![action, _isUserInitiated] }
    } else {
        (unsafe { action.navigationType() }) == WKNavigationType::LinkActivated
    }
}

pub(super) fn page_delegate(web: &WKWebView) -> Option<Retained<PageDelegate>> {
    unsafe { web.navigationDelegate() }
        .and_then(|delegate| delegate.downcast::<PageDelegate>().ok())
}

fn load_dropped(web: &WKWebView) -> bool {
    page_delegate(web).is_some_and(|delegate| delegate.ivars().stopped_load.get().dropped())
}

fn list_lags(web: &WKWebView) -> bool {
    page_delegate(web)
        .is_some_and(|delegate| delegate.ivars().history_step.borrow().missed().is_some())
}

pub fn still_loading(web: &WKWebView) -> bool {
    !load_dropped(web) && unsafe { web.isLoading() }
}

fn listed_address(web: &WKWebView) -> Option<Retained<NSURL>> {
    shown_entry(web).map(|item| unsafe { item.URL() })
}

fn committed_address(web: &WKWebView) -> Option<Retained<NSURL>> {
    if !load_dropped(web) && !list_lags(web) {
        return listed_address(web);
    }
    if !responds(web, sel!(_committedURL)) {
        return None;
    }
    unsafe { msg_send![web, _committedURL] }
}

pub fn shown_address(web: &WKWebView) -> Option<Retained<NSURL>> {
    if load_dropped(web) {
        return committed_address(web).or_else(|| listed_address(web));
    }
    unsafe { web.URL() }
}

pub fn current_url(web: &WKWebView) -> String {
    shown_address(web)
        .or_else(|| listed_address(web))
        .and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn theme_hex(web: &WKWebView) -> Option<String> {
    unsafe {
        let color: Option<Retained<AnyObject>> = msg_send![web, themeColor];
        let color = color?;
        let space: Retained<AnyObject> = msg_send![objc2::class!(NSColorSpace), sRGBColorSpace];
        let rgb: Option<Retained<AnyObject>> = msg_send![&*color, colorUsingColorSpace: &*space];
        let rgb = rgb?;
        let r: f64 = msg_send![&*rgb, redComponent];
        let g: f64 = msg_send![&*rgb, greenComponent];
        let b: f64 = msg_send![&*rgb, blueComponent];
        Some(hex_color(r, g, b))
    }
}

pub(super) fn committed_url(web: &WKWebView) -> String {
    committed_address(web)
        .and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
        .unwrap_or_default()
}

pub(super) fn snapshot(web: &WKWebView) -> WebKitNavigation {
    unsafe {
        WebKitNavigation {
            url: current_url(web),
            committed_url: committed_url(web),
            title: web.title().map(|t| t.to_string()).unwrap_or_default(),
            can_go_back: can_go_back(web),
            can_go_forward: can_go_forward(web),
            loading: still_loading(web),
            theme_color: theme_hex(web),
        }
    }
}

pub(super) fn main_frame_url(action: &WKNavigationAction) -> Option<String> {
    let main = unsafe { action.targetFrame() }.is_some_and(|f| unsafe { f.isMainFrame() });
    if !main {
        return None;
    }
    unsafe { action.request() }
        .URL()
        .and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
}
