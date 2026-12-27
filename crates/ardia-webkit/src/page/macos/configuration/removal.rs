use std::rc::Rc;

use futures::channel::oneshot;

use super::*;

struct Removals {
    left: Vec<String>,
    waiting: usize,
    done: Option<oneshot::Sender<Vec<String>>>,
}

pub const HAS_STORES: bool = true;

pub fn remove_stores(profiles: Vec<String>) -> oneshot::Receiver<Vec<String>> {
    let (done, left) = oneshot::channel();
    let Some(mtm) = MainThreadMarker::new() else {
        let _ = done.send(profiles);
        return left;
    };
    for profile in &profiles {
        crate::platform::site_data::native::close(profile);
        let released = STORES.with(|stores| stores.borrow_mut().remove(profile));
        drop(released);
    }
    start_webkit_before_store_calls(mtm);
    let carried = crate::counted::carried();
    let asked = RefCell::new(Some((profiles, done)));
    let listed = RcBlock::new(move |ids: NonNull<NSArray<NSUUID>>| {
        let _counting = carried.enter();
        if let Some((profiles, done)) = asked.take() {
            let ids = unsafe { ids.as_ref() };
            let ids: Vec<String> = ids.iter().map(|id| id.UUIDString().to_string()).collect();
            remove_listed(mtm, profiles, &ids, done);
        }
    });
    unsafe { WKWebsiteDataStore::fetchAllDataStoreIdentifiers(&listed, mtm) };
    left
}

fn start_webkit_before_store_calls(mtm: MainThreadMarker) {
    drop(unsafe { WKWebViewConfiguration::new(mtm) });
}

fn remove_listed(
    mtm: MainThreadMarker,
    profiles: Vec<String>,
    listed: &[String],
    done: oneshot::Sender<Vec<String>>,
) {
    let stores: Vec<_> = profiles
        .into_iter()
        .filter_map(|profile| Some((store_uuid(&profile)?, profile)))
        .filter(|(uuid, _)| listed.contains(&uuid.UUIDString().to_string()))
        .collect();
    if stores.is_empty() {
        let _ = done.send(Vec::new());
        return;
    }
    let removals = Rc::new(RefCell::new(Removals {
        left: Vec::new(),
        waiting: stores.len(),
        done: Some(done),
    }));
    for (uuid, profile) in stores {
        let removals = Rc::clone(&removals);
        let carried = crate::counted::carried();
        let answered = RcBlock::new(move |problem: *mut NSError| {
            let _counting = carried.enter();
            settle(&removals, &profile, unsafe { problem.as_ref() });
        });
        unsafe {
            WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
                &uuid, &answered, mtm,
            );
        }
    }
}

fn settle(removals: &RefCell<Removals>, profile: &str, problem: Option<&NSError>) {
    let finished = {
        let mut removals = removals.borrow_mut();
        if let Some(problem) = problem {
            log::debug!("WebKit kept a store: {}", problem.localizedDescription());
            removals.left.push(profile.to_owned());
        }
        removals.waiting = removals.waiting.saturating_sub(1);
        if removals.waiting > 0 {
            return;
        }
        let left = std::mem::take(&mut removals.left);
        removals.done.take().map(|done| (done, left))
    };
    if let Some((done, left)) = finished {
        let _ = done.send(left);
    }
}
