use super::*;
#[cfg(not(any(test, feature = "test-hooks")))]
use crate::content_rules::on_main_after as look_later;
use crate::page::lost_step::{Overdue, PATIENCE_TO_START, Wait};

fn is(asked: &Retained<WKNavigation>, navigation: Option<&WKNavigation>) -> bool {
    navigation.is_some_and(|navigation| std::ptr::eq(&**asked, navigation))
}

pub(super) fn sends(action: &WKNavigationAction) -> bool {
    let method = unsafe { action.request() }.HTTPMethod();
    method.is_some_and(|method| method.to_string() != "GET")
}

pub(super) fn note_history_step(
    delegate: &PageDelegate,
    action: &WKNavigationAction,
) -> Option<Retained<WKNavigation>> {
    let navigation = main_frame_navigation(action)
        .and_then(|navigation| unsafe { Retained::retain(navigation.cast_mut()) })?;
    let asked = unsafe { action.request() }.URL();
    let same = |one: &Retained<WKNavigation>, other: &Retained<WKNavigation>| {
        Retained::as_ptr(one) == Retained::as_ptr(other)
    };
    let leads_to = |item: &Retained<WKBackForwardListItem>| asked == Some(unsafe { item.URL() });
    let ivars = delegate.ivars();
    ivars
        .history_step
        .borrow_mut()
        .asked(navigation.clone(), same, leads_to);
    ivars
        .lost_step
        .borrow_mut()
        .asked(navigation.clone(), !sends(action), same, leads_to);
    Some(navigation)
}

pub(super) fn note_allowed(web: &WKWebView, asked: Option<&WKNavigation>) {
    if let Some(delegate) = page_delegate(web) {
        let wait = delegate
            .ivars()
            .lost_step
            .borrow_mut()
            .allowed(|navigation| is(navigation, asked));
        watch_lost_step(&delegate, wait);
    }
}

pub(super) fn note_started(delegate: &PageDelegate, navigation: Option<&WKNavigation>) {
    #[cfg(any(test, feature = "test-hooks"))]
    test_waits::note_event("started".to_owned());
    let mut lost_step = delegate.ivars().lost_step.borrow_mut();
    lost_step.started(|asked| is(asked, navigation));
}

pub(super) fn note_settled(delegate: &PageDelegate, navigation: Option<&WKNavigation>) {
    let mut lost_step = delegate.ivars().lost_step.borrow_mut();
    lost_step.settled(|asked| is(asked, navigation));
}

pub(super) fn note_landed(delegate: &PageDelegate, web: &WKWebView) {
    let listed = unsafe { web.backForwardList().currentItem() };
    if listed.map(|item| unsafe { item.URL() }) == shown_address(web) {
        delegate.ivars().lost_step.borrow_mut().landed();
    }
}

pub(super) fn note_answer(delegate: &PageDelegate, response: &AnyObject) {
    let main: bool = unsafe { msg_send![response, isForMainFrame] };
    if main {
        delegate.ivars().lost_step.borrow_mut().answered();
    }
}

pub(super) fn note_progress(delegate: &PageDelegate, progress: f64) {
    if progress > PROGRESS_BEFORE_START {
        let wait = delegate.ivars().lost_step.borrow_mut().data_came();
        watch_lost_step(delegate, wait);
    }
}

pub(super) fn watch_lost_step(delegate: &PageDelegate, wait: Option<Wait>) {
    let tab = delegate.ivars().tab.borrow().clone();
    if let (Some(tab), Some(Wait { ticket, seconds })) = (tab, wait) {
        let generation = delegate.ivars().generation.get();
        look_later(seconds, move || {
            if let Some(delegate) = delegate_of(&tab)
                && delegate.ivars().generation.get() == generation
            {
                look_again(&delegate, ticket);
            }
        });
    }
}

#[cfg(any(test, feature = "test-hooks"))]
fn look_later(seconds: f64, look: impl FnOnce() + Send + 'static) {
    if let Some(look) = test_waits::note(seconds, Box::new(look)) {
        crate::content_rules::on_main_after(seconds, look);
    }
}

#[cfg(any(test, feature = "test-hooks"))]
pub mod test_waits {
    use std::cell::RefCell;

    type Look = Box<dyn FnOnce() + Send>;

    #[derive(Default)]
    struct Waits {
        seen: Vec<f64>,
        events: Vec<String>,
        held: Option<Vec<crate::counted::Counted<Look>>>,
    }

    thread_local! {
        static WAITS: RefCell<Waits> = RefCell::default();
    }

    pub(super) fn note(seconds: f64, look: Look) -> Option<Look> {
        WAITS.with_borrow_mut(|waits| {
            waits.seen.push(seconds);
            match &mut waits.held {
                Some(held) => {
                    held.push(crate::counted::Counted::new(look));
                    None
                }
                None => Some(look),
            }
        })
    }

    pub(in super::super) fn note_event(event: String) {
        WAITS.with_borrow_mut(|waits| waits.events.push(event));
    }

    pub fn take_load_events_for_test() -> Vec<String> {
        WAITS.with_borrow_mut(|waits| std::mem::take(&mut waits.events))
    }

    pub fn load_started_for_test() -> bool {
        WAITS.with_borrow(|waits| waits.events.iter().any(|event| event == "started"))
    }

    pub fn forget_lost_step_waits_for_test() {
        WAITS.with_borrow_mut(|waits| waits.seen.clear());
    }

    pub fn saw_lost_step_for_test() -> bool {
        let to_show = crate::page::lost_step::PATIENCE_TO_SHOW;
        WAITS.with_borrow(|waits| waits.seen.contains(&to_show))
    }

    pub fn hold_lost_step_waits_for_test() {
        WAITS.with_borrow_mut(|waits| waits.held = Some(Vec::new()));
    }

    pub fn end_lost_step_waits_for_test() {
        let held = WAITS.with_borrow_mut(|waits| waits.held.take());
        for look in held.into_iter().flatten() {
            look.run(|look| look());
        }
    }
}

fn look_again(delegate: &PageDelegate, ticket: u64) {
    let Some(web) = delegate.web() else {
        return;
    };
    let ivars = delegate.ivars();
    if !ivars.lost_step.borrow().waits_for(ticket) {
        return;
    }
    let runs = unsafe { web.estimatedProgress() } > PROGRESS_BEFORE_START;
    let another_runs = runs && ivars.lost_step.borrow().waits_for_start();
    let newer_waits = ivars.first_load.waiting();
    if !still_loading(&web) || another_runs || newer_waits {
        return ivars.lost_step.borrow_mut().ended();
    }
    let asking = known_safety(delegate, |s| s.shown.is_some() || !s.waiting.is_empty());
    if asking == Some(true) {
        let seconds = PATIENCE_TO_START;
        return watch_lost_step(delegate, Some(Wait { ticket, seconds }));
    }
    let stop_waits = ivars.early_stop.borrow().holding();
    let overdue = ivars.lost_step.borrow_mut().overdue(ticket, stop_waits);
    match overdue {
        Some(Overdue::GoAgain) => {
            ardia_telemetry::counts::count("webkit_lost_history_steps_repeated");
            queue_delegate_step(delegate, Step::RepeatLost);
        }
        Some(Overdue::EndLoad) => {
            ardia_telemetry::counts::count("webkit_lost_history_steps_stopped");
            delegate.track_stop(StoppedLoad::forgotten);
            show_stopped_load(delegate, &web);
        }
        None => {}
    }
}

pub(super) fn shown_entry(web: &WKWebView) -> Option<Retained<WKBackForwardListItem>> {
    let listed = unsafe { web.backForwardList().currentItem() }?;
    let delegate = page_delegate(web)?;
    let lost_step = delegate.ivars().lost_step.borrow();
    let shown = lost_step.shown_instead_of(&listed).cloned();
    Some(shown.unwrap_or(listed))
}

fn place_of(web: &WKWebView, entry: &WKBackForwardListItem) -> Option<isize> {
    let list = unsafe { web.backForwardList() };
    let (before, after) = unsafe { (list.backList().len(), list.forwardList().len()) };
    (-(before as isize)..=after as isize)
        .find(|at| unsafe { list.itemAtIndex(*at) }.is_some_and(|item| &*item == entry))
}

pub(super) fn shown_at(web: &WKWebView) -> isize {
    let shown = shown_entry(web);
    if shown == unsafe { web.backForwardList().currentItem() } {
        return 0;
    }
    shown.and_then(|shown| place_of(web, &shown)).unwrap_or(0)
}

pub(super) fn strays_from_shown(delegate: &PageDelegate, web: &WKWebView) -> bool {
    let lost_step = &delegate.ivars().lost_step;
    let mut stepping = lost_step.borrow_mut();
    let Some((heading, shown, lost)) = stepping.stray_heading() else {
        return false;
    };
    let place = |entry: &WKBackForwardListItem| place_of(web, entry);
    let (Some(to), Some(from), Some(shown)) = (place(heading), place(lost), place(shown)) else {
        return false;
    };
    let right = shown + to - from;
    if to == from || right == to {
        return false;
    }
    ardia_telemetry::counts::count("webkit_history_steps_redirected");
    stepping.go_instead(unsafe { web.backForwardList().itemAtIndex(right) });
    true
}

pub(super) fn entry_beside_shown(
    web: &WKWebView,
    by: isize,
) -> Option<Retained<WKBackForwardListItem>> {
    unsafe { web.backForwardList().itemAtIndex(shown_at(web) + by) }
}

pub fn can_go_back(web: &WKWebView) -> bool {
    match shown_at(web) {
        0 => unsafe { web.canGoBack() },
        _ => entry_beside_shown(web, -1).is_some(),
    }
}

pub fn can_go_forward(web: &WKWebView) -> bool {
    match shown_at(web) {
        0 => unsafe { web.canGoForward() },
        _ => entry_beside_shown(web, 1).is_some(),
    }
}
