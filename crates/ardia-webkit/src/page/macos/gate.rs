use super::*;

pub(super) fn queue_step(tab: TabId, web: &Retained<WKWebView>, ticket: u64, step: Step) {
    let target = Weak::from_retained(web);
    begin_step(
        ticket,
        step,
        move || target.load().map(|web| OpeningPage { tab, web }),
        |run| crate::content_rules::when_ready(1.0, run),
        note_step,
    );
}

fn delegate_ticket(delegate: &PageDelegate) -> Option<(TabId, Retained<WKWebView>, u64)> {
    let tab = delegate.ivars().tab.borrow().clone();
    let armed = tab
        .zip(delegate.web())
        .map(|(tab, web)| (tab, web, delegate.ivars().first_load.arm()));
    if armed.is_none() {
        ardia_telemetry::counts::count("webkit_navigations_dropped_after_close");
    }
    armed
}

pub(super) fn queue_delegate_load(delegate: &PageDelegate, url: String) {
    if let Some((tab, web, ticket)) = delegate_ticket(delegate) {
        queue_navigation(tab, &web, ticket, url);
    }
}

pub(super) fn queue_delegate_step(delegate: &PageDelegate, step: Step) {
    if let Some((tab, web, ticket)) = delegate_ticket(delegate) {
        queue_step(tab, &web, ticket, step);
    }
}

impl StepTarget for OpeningPage {
    fn step(&self, step: Step) {
        let Some(delegate) = delegate_of(&self.tab) else {
            return;
        };
        let list = unsafe { self.web.backForwardList() };
        let target = match step {
            Step::Back => entry_beside_shown(&self.web, -1),
            Step::Forward => entry_beside_shown(&self.web, 1),
            Step::LeaveError => unsafe { list.backItem() },
            Step::ReachMissedEntry => delegate.ivars().history_step.borrow().missed().cloned(),
            Step::RepeatLost => delegate.ivars().lost_step.borrow_mut().take_lost(),
            Step::Reload { .. } | Step::ProceedThroughError => None,
        };
        let repeats = step == Step::RepeatLost;
        if target.is_some() && !repeats && delegate.ivars().stopped_load.get().unshown() {
            stop_load(&delegate, &self.web);
        }
        let entry = target.as_deref().map(item_url);
        let shown = Some(current_url(&self.web));
        let (sent, asked) = unsafe {
            match step {
                Step::Back | Step::Forward if shown_at(&self.web) != 0 => {
                    let next = target.as_deref();
                    let sent = next.and_then(|item| self.web.goToBackForwardListItem(item));
                    (sent, entry)
                }
                Step::Back => (self.web.goBack(), entry),
                Step::Forward => (self.web.goForward(), entry),
                Step::Reload { from_origin } => match take_error_reload(&delegate) {
                    Some(url) => (start_loading(&self.web, &url), Some(url)),
                    None if !has_document(&self.web) => {
                        let typed = delegate.ivars().asked_address.borrow().clone();
                        match (typed, list.currentItem()) {
                            (Some(url), _) => (start_loading(&self.web, &url), Some(url)),
                            (None, Some(item)) => {
                                let sent = self.web.goToBackForwardListItem(&item);
                                (sent, Some(item_url(&item)))
                            }
                            (None, None) => (None, None),
                        }
                    }
                    None if from_origin => (self.web.reloadFromOrigin(), shown),
                    None => (self.web.reload(), shown),
                },
                Step::LeaveError if self.web.canGoBack() => (self.web.goBack(), entry),
                Step::LeaveError => {
                    leave_error(&delegate);
                    (start_loading(&self.web, "about:blank"), None)
                }
                Step::ReachMissedEntry => {
                    let sent = target
                        .as_deref()
                        .and_then(|item| self.web.goToBackForwardListItem(item));
                    let mut history_step = delegate.ivars().history_step.borrow_mut();
                    history_step.repairing(sent.clone());
                    (sent, entry)
                }
                Step::RepeatLost => {
                    let sent = target
                        .as_deref()
                        .and_then(|item| self.web.goToBackForwardListItem(item));
                    let mut lost_step = delegate.ivars().lost_step.borrow_mut();
                    lost_step.went_again(sent.clone());
                    (sent, entry)
                }
                Step::ProceedThroughError => match take_proceed(&delegate) {
                    Some(url) => (start_loading(&self.web, &url), Some(url)),
                    None => (None, None),
                },
            }
        };
        if sent.is_some() && matches!(step, Step::Back | Step::Forward) {
            delegate.ivars().asked_address.take();
        }
        note_asked(&delegate, asked.filter(|_| sent.is_some()));
        note_sent(&delegate, sent);
    }
}

pub(super) fn note_history_step(delegate: &PageDelegate, action: &WKNavigationAction) {
    if unsafe { action.navigationType() } != WKNavigationType::BackForward {
        return;
    }
    let asked = unsafe { action.request() }.URL();
    let navigation = main_frame_navigation(action)
        .and_then(|navigation| unsafe { Retained::retain(navigation.cast_mut()) });
    if let Some(navigation) = navigation {
        delegate.ivars().history_step.borrow_mut().asked(
            navigation,
            |one, other| std::ptr::eq(&**one, &**other),
            |item| asked == Some(unsafe { item.URL() }),
        );
    }
}

pub(super) fn compare_with_history(
    delegate: &PageDelegate,
    web: &WKWebView,
    navigation: Option<&WKNavigation>,
) {
    let listed = unsafe { web.backForwardList().currentItem() };
    delegate.ivars().history_step.borrow_mut().committed(
        |asked| navigation.is_some_and(|committed| std::ptr::eq(&**asked, committed)),
        |item| {
            listed.as_ref().map(Retained::as_ptr) != Some(Retained::as_ptr(item))
                && shown_address(web) == Some(unsafe { item.URL() })
        },
    );
}

pub(super) fn finish_history_step(delegate: &PageDelegate) {
    let missed = delegate.ivars().history_step.borrow().missed().is_some();
    if missed && !delegate.ivars().first_load.waiting() {
        ardia_telemetry::counts::count("webkit_history_steps_repaired");
        queue_delegate_step(delegate, Step::ReachMissedEntry);
    }
}

pub(super) fn item_url(item: &objc2_web_kit::WKBackForwardListItem) -> String {
    unsafe { item.URL() }
        .absoluteString()
        .map(|url| url.to_string())
        .unwrap_or_default()
}

pub(super) fn note_asked(delegate: &PageDelegate, url: Option<String>) {
    if let Some(url) = url.filter(|url| !url.is_empty()) {
        delegate.ivars().own_requests.borrow_mut().sent(url);
    }
}

pub(super) fn sent_by_browser(delegate: &PageDelegate, url: &str) -> bool {
    !delegate
        .ivars()
        .own_requests
        .borrow_mut()
        .started_by_page(|sent| same_request(sent, url))
}

pub(super) fn queue_page_decision(delegate: &PageDelegate, settle: PageHold) {
    if delegate.ivars().first_load.waiting() {
        ardia_telemetry::counts::count("webkit_queued_requests_dropped_for_page_navigation");
    }
    let ticket = delegate.ivars().first_load.hold_page(settle);
    let target = Weak::from_retained(&delegate.retain());
    begin_page_navigation(
        ticket,
        move || target.load().map(|delegate| DecidingPage { delegate }),
        |run| crate::content_rules::when_ready(1.0, run),
    );
    if delegate.ivars().first_load.holding_page() {
        ardia_telemetry::counts::count("webkit_page_navigations_held_for_rules");
    }
}

struct DecidingPage {
    delegate: Retained<PageDelegate>,
}

impl PageNavigationTarget for DecidingPage {
    fn owned(&self) -> bool {
        let tab = self.delegate.ivars().tab.borrow().clone();
        tab.and_then(|tab| {
            with_page(&tab, |page| {
                Retained::as_ptr(&page.delegate) == Retained::as_ptr(&self.delegate)
            })
        })
        .unwrap_or(false)
    }

    fn take_held(&self, ticket: u64) -> Option<PageHold> {
        self.delegate.ivars().first_load.take_page(ticket)
    }
}

pub(super) fn delegate_of(tab: &TabId) -> Option<Retained<PageDelegate>> {
    with_page(tab, |page| page.delegate.clone())
}

pub(super) fn note_sent(delegate: &PageDelegate, sent: Option<Retained<WKNavigation>>) {
    if let Some(navigation) = sent {
        delegate
            .ivars()
            .early_stop
            .borrow_mut()
            .sent(navigation.clone());
        delegate
            .ivars()
            .own_navigations
            .borrow_mut()
            .sent(navigation);
        if delegate.track_stop(StoppedLoad::replaced) {
            delegate.queue_navigation();
        }
    }
}

pub(super) fn stop_load(delegate: &PageDelegate, web: &WKWebView) {
    delegate.track_stop(StoppedLoad::stop_pressed);
    let wait = delegate.ivars().lost_step.borrow_mut().stopped();
    unsafe { web.stopLoading() };
    let loading = still_loading(web);
    if !delegate.track_stop(|load| load.stop_sent(loading)) {
        return watch_lost_step(delegate, wait);
    }
    ardia_telemetry::counts::count("webkit_stopped_redirects_ended_by_ardia");
    show_stopped_load(delegate, web);
}

pub(super) fn show_stopped_load(delegate: &PageDelegate, web: &WKWebView) {
    if delegate.ivars().site_data_navigation.take().is_some() {
        delegate.emit(WebKitEvent::PendingLoadEnded);
    }
    reveal_initial_page(web);
    emit_security(delegate);
    delegate.queue_navigation();
}

pub(super) fn note_restoring(delegate: &PageDelegate) {
    delegate.ivars().own_navigations.borrow_mut().restoring();
    delegate.ivars().early_stop.borrow_mut().restoring();
}

pub(super) const PROGRESS_BEFORE_START: f64 = 0.1;

pub(super) fn hold_stop_until_start(delegate: &PageDelegate, web: &WKWebView) -> bool {
    let start_pending =
        still_loading(web) && unsafe { web.estimatedProgress() } <= PROGRESS_BEFORE_START;
    delegate.ivars().early_stop.borrow_mut().hold(start_pending)
}

pub(super) fn refuse_stopped_load(delegate: &PageDelegate, action: &WKNavigationAction) -> bool {
    main_frame_navigation(action).is_some_and(|asked| {
        delegate
            .ivars()
            .early_stop
            .borrow_mut()
            .refuse(|sent| Retained::as_ptr(sent) == asked)
    })
}

pub(super) fn pass_on_held_stop(
    delegate: &PageDelegate,
    web: &WKWebView,
    navigation: Option<&WKNavigation>,
    by: StartedBy,
) {
    let stopped = delegate
        .ivars()
        .early_stop
        .borrow_mut()
        .started(by, |sent| {
            navigation.is_some_and(|started| std::ptr::eq(&**sent, started))
        });
    if stopped {
        stop_load(delegate, web);
    }
}

pub(super) fn drop_waiting_for_page_navigation(
    delegate: &PageDelegate,
    navigation: Option<&WKNavigation>,
) -> StartedBy {
    let Some(navigation) = navigation else {
        return StartedBy::Ardia;
    };
    let by = delegate
        .ivars()
        .own_navigations
        .borrow_mut()
        .started(|sent| std::ptr::eq(&**sent, navigation));
    if by == StartedBy::Page && delegate.ivars().first_load.waiting() {
        delegate.ivars().first_load.drop_own();
        ardia_telemetry::counts::count("webkit_queued_requests_dropped_for_page_navigation");
    }
    by
}

fn note_step(outcome: FirstLoadOutcome) {
    match outcome {
        FirstLoadOutcome::Closed => {
            ardia_telemetry::counts::count("webkit_history_steps_dropped_after_close");
        }
        FirstLoadOutcome::Superseded => {
            ardia_telemetry::counts::count("webkit_history_steps_superseded_while_waiting");
        }
        FirstLoadOutcome::Restored
        | FirstLoadOutcome::RestoreFellBack
        | FirstLoadOutcome::HistoryCleared
        | FirstLoadOutcome::Loaded => {}
    }
}
