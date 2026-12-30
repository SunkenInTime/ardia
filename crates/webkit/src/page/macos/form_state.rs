use std::rc::Rc;

use super::*;
use crate::content_rules::on_main_after;

type Waiter = Box<dyn FnOnce(Option<SavedHistory>)>;

struct Pending {
    web: Retained<WKWebView>,
    item: Retained<WKBackForwardListItem>,
    save: HistorySave,
    waiters: Vec<crate::counted::Counted<Waiter>>,
}

thread_local! {
    static PENDING: RefCell<HashMap<u64, crate::counted::Counted<Pending>>> = RefCell::new(HashMap::new());
}

fn start(web: Retained<WKWebView>, save: HistorySave) {
    let Some(item) = (unsafe { web.backForwardList().currentItem() }) else {
        return;
    };
    let id = save.ticket;
    let pending = Pending {
        web: web.clone(),
        item,
        save,
        waiters: Vec::new(),
    };
    PENDING.with(|all| {
        all.borrow_mut()
            .insert(id, crate::counted::Counted::new(pending))
    });
    web.setHidden(true);
    on_main_after(1.0, move || finish(id));
    probe(id);
}

fn probe(id: u64) {
    let Some(web) = PENDING.with(|all| all.borrow().get(&id).map(|p| p.get().web.clone())) else {
        return;
    };
    let carried = crate::counted::carried();
    let reply = RcBlock::new(move |value: *mut AnyObject, _: *mut NSError| {
        let _counting = carried.enter();
        let hidden = unsafe { value.as_ref() }
            .and_then(|v| v.downcast_ref::<NSNumber>())
            .is_some_and(|n| n.boolValue());
        if hidden {
            on_main_after(0.0, move || finish(id));
        } else {
            on_main_after(0.016, move || probe(id));
        }
    });
    unsafe {
        let world = WKContentWorld::worldWithName(&ns("ardia"), MainThreadMarker::from(&*web));
        web.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
            &ns("document.hidden"),
            None,
            &world,
            Some(&reply),
        );
    }
}

fn finish(id: u64) {
    let Some(pending) = PENDING.with(|all| all.borrow_mut().remove(&id)) else {
        return;
    };
    let _counting = pending.enter();
    let pending = pending.into_inner();
    let current = unsafe { pending.web.backForwardList().currentItem() };
    let fresh = current
        .filter(|item| Retained::as_ptr(item) == Retained::as_ptr(&pending.item))
        .and_then(|_| live_history(&pending.web))
        .and_then(|list| saved_lists::refresh(pending.save, list));
    for waiter in pending.waiters {
        waiter.run(|run| run(fresh.clone()));
    }
}

pub(super) fn after(id: Option<u64>, run: impl FnOnce(Option<SavedHistory>) + 'static) {
    let mut run = Some(run);
    if let Some(id) = id {
        PENDING.with(|all| {
            if let Some(pending) = all.borrow_mut().get_mut(&id)
                && let Some(run) = run.take()
            {
                pending
                    .get_mut()
                    .waiters
                    .push(crate::counted::Counted::new(Box::new(run)));
            }
        });
    }
    if let Some(run) = run {
        run(None);
    }
}

pub(super) fn save_on_close(delegate: &PageDelegate) {
    let Some(save) = history_snapshot(delegate) else {
        return;
    };
    if !pump_closed()
        && let Some(web) = delegate.web()
        && web_shown_in_window(&web)
        && !fullscreen_state(&web).is_active()
    {
        saved_lists::queue_save(save.clone());
        start(web, save);
    } else {
        saved_lists::queue_save(save);
    }
}

pub(super) fn before_teardown(web: &WKWebView, run: impl FnOnce() + 'static) {
    let id = PENDING.with(|all| {
        all.borrow()
            .iter()
            .find_map(|(&id, p)| std::ptr::eq(&*p.get().web, web).then_some(id))
    });
    after(id, move |_| run());
}

pub(super) fn pending_restore(spec: &PageSpec) -> Option<u64> {
    if spec.private || spec.history != crate::page::OpeningHistory::Saved {
        return None;
    }
    let source = COPIED_HISTORY.with(|copies| {
        copies
            .borrow()
            .get(&spec.tab)
            .filter(|copy| copy.profile == spec.profile && text::same_page(&copy.url, &spec.url))
            .map(|copy| copy.source.clone())
    });
    let folder = history_folder(&spec.profile)?;
    let file = folder.join(text::hex_upper(
        source.as_ref().unwrap_or(&spec.tab).as_str(),
    ));
    PENDING.with(|all| {
        all.borrow()
            .values()
            .map(crate::counted::Counted::get)
            .filter(|p| {
                p.save.file == file
                    && p.save.body["url"]
                        .as_str()
                        .is_some_and(|url| text::same_page(url, &spec.url))
            })
            .map(|p| p.save.ticket)
            .max()
    })
}

pub fn after_form_state(done: impl FnOnce() + 'static) {
    let visible: Vec<_> = PAGES.with(|pages| {
        pages
            .borrow()
            .iter()
            .filter(|(_, p)| web_shown_in_window(&p.web) && !fullscreen_state(&p.web).is_active())
            .map(|(tab, p)| (tab.clone(), p.web.clone(), p.delegate.clone()))
            .collect()
    });
    let mut hidden = Vec::new();
    for (tab, web, delegate) in visible {
        if let Some(save) = history_snapshot(&delegate) {
            start(web.clone(), save);
            hidden.push((tab, web));
        }
    }
    let ids: Vec<_> = PENDING.with(|all| all.borrow().keys().copied().collect());
    if ids.is_empty() {
        return done();
    }
    let last = Rc::new(Cell::new(Some(move || {
        for (tab, web) in hidden {
            if owns_view(&tab, &web) {
                web.setHidden(false);
            }
        }
        done();
    })));
    for id in ids {
        let last = last.clone();
        after(Some(id), move |_| {
            if let Ok(last) = Rc::try_unwrap(last)
                && let Some(run) = last.take()
            {
                run();
            }
        });
    }
}

pub(super) fn drain() {
    let ids: Vec<_> = PENDING.with(|all| all.borrow().keys().copied().collect());
    for id in ids {
        finish(id);
    }
}
