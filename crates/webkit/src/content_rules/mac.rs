use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_foundation::{NSArray, NSBundle, NSError, NSNumber, NSString, NSURL};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKUserContentController, WKWebpagePreferences,
};
use serde_json::{Value, json};

use super::extras::{CosmeticIndex, Extras, ScriptletSources, StrictBlock};
use super::scripts::Scripts;
use content_rules::compile_guard::{self, CompileMarker};
use content_rules::rule_key::{self, Next};
use content_rules::user_filters::{self, Bisect, RejectedUserFilters, UserFilters};
use content_rules::{
    Bundled, FOLDER, Settings, assemble, filter_files, host_of, identifiers, key, note_change,
    read_settings, stale, trusted, wanted_rulesets,
};

mod compiling;
mod helper;
mod isolation;
mod saves;
mod submission;
use compiling::compile_lists;
pub use helper::enter_if_requested;
use isolation::isolate_uncompiled;
#[cfg(any(test, feature = "test-hooks"))]
pub use saves::use_user_filters;
use saves::{remove_marker, save_marker, save_rejected, save_settings};
pub use saves::{unfinished_saves, user_filters_text, user_filters_text_if};
use submission::Gather;

type Job = Box<dyn FnOnce() + Send>;
type Finish = Rc<dyn Fn(&Bisect, usize)>;
type Waiter = Rc<RefCell<Option<Box<dyn FnOnce()>>>>;
type ListSet = Vec<Retained<WKContentRuleList>>;
type ApplyStep = (Retained<WKUserContentController>, ListSet, ListSet);

#[repr(C)]
struct DispatchQueue {
    _opaque: [u8; 0],
}

unsafe extern "C" {
    static _dispatch_main_q: DispatchQueue;
    fn dispatch_async_f(
        queue: *const DispatchQueue,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn dispatch_after_f(
        when: u64,
        queue: *const DispatchQueue,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn dispatch_time(when: u64, delta: i64) -> u64;
}

extern "C" fn run_job(context: *mut c_void) {
    let job = unsafe { Box::from_raw(context.cast::<Job>()) };
    job();
}

fn on_main(job: impl FnOnce() + Send + 'static) {
    let carried = crate::counted::carried();
    let boxed: Box<Job> = Box::new(Box::new(move || {
        let _counting = carried.enter();
        job()
    }));
    unsafe {
        dispatch_async_f(
            &raw const _dispatch_main_q,
            Box::into_raw(boxed).cast(),
            run_job,
        )
    };
}

pub(crate) fn on_main_after(seconds: f64, job: impl FnOnce() + Send + 'static) {
    let carried = crate::counted::carried();
    let boxed: Box<Job> = Box::new(Box::new(move || {
        let _counting = carried.enter();
        job()
    }));
    let nanos = (seconds.max(0.0) * 1e9) as i64;
    unsafe {
        dispatch_after_f(
            dispatch_time(0, nanos),
            &raw const _dispatch_main_q,
            Box::into_raw(boxed).cast(),
            run_job,
        )
    };
}

struct SendBox<T>(T);
unsafe impl<T> Send for SendBox<T> {}

struct Applied {
    controller: Weak<WKUserContentController>,
    key: String,
    lists: Vec<Retained<WKContentRuleList>>,
}

#[derive(Default)]
struct Blocker {
    configured: bool,
    began: bool,
    loaded_settings: bool,
    base: Option<PathBuf>,
    rules_directory: Option<PathBuf>,
    bundled: Option<Bundled>,
    store: Option<Retained<WKContentRuleListStore>>,
    settings: Settings,
    lists: Vec<Retained<WKContentRuleList>>,
    lists_key: String,
    loaded_key: String,
    loading_key: Option<String>,
    desired_key: String,
    failed_key: Option<String>,
    ready: bool,
    waiters: Vec<Waiter>,
    last_compile_ms: f64,
    last_error: Option<String>,
    applied: Vec<Applied>,
    extras_key: String,
    extras: Option<Rc<Extras>>,
    active: Option<Rc<Extras>>,
    extras_ready: bool,
    strict_passes: HashMap<String, HashSet<String>>,
    scripts: Scripts,
    user: UserFilters,
    rejected_user: Option<RejectedUserFilters>,
    user_files: Option<UserFiles>,
    begin_waiting: bool,
    user_edited: bool,
    compile_guard: compile_guard::Guard,
    turns: saves::InOrder,
    helper_ends: Option<CompileMarker>,
}

#[derive(Default)]
struct UserFiles {
    user: UserFilters,
    rejected: Option<RejectedUserFilters>,
    compile_marker: Option<CompileMarker>,
}

fn read_user_files(base: &Path) -> UserFiles {
    let _ = std::fs::create_dir_all(base.join("Store"));
    UserFiles {
        user: filter_files::read(base),
        rejected: filter_files::read_rejected(base),
        compile_marker: compile_guard::read(base),
    }
}

fn prefetch_user_files(base: Option<PathBuf>) {
    let Some(base) = base else {
        with(|b| b.user_files = Some(UserFiles::default()));
        return;
    };
    let carried = crate::counted::carried();
    let spawned = std::thread::Builder::new()
        .name("ardia-content-rules-files".into())
        .spawn(move || {
            let _counting = carried.enter();
            let files = SendBox(read_user_files(&base));
            on_main(move || {
                let files = files;
                user_files_arrived(files.0);
            });
        });
    if let Err(problem) = spawned {
        log::warn!("content blocker user filters start empty: {problem}");
        with(|b| b.user_files = Some(UserFiles::default()));
    }
}

fn user_files_arrived(files: UserFiles) {
    let fresh = with(|b| {
        if b.began && b.begin_waiting {
            b.begin_waiting = false;
            finish_begin(b, files);
            true
        } else {
            b.user_files = Some(files);
            false
        }
    });
    if fresh {
        reselect();
        apply_all();
    }
}

thread_local! {
    static BLOCKER: RefCell<Blocker> = RefCell::new(Blocker::default());
}

fn with<R>(f: impl FnOnce(&mut Blocker) -> R) -> R {
    BLOCKER.with(|blocker| f(&mut blocker.borrow_mut()))
}

fn resources_directory(resources: Option<PathBuf>) -> Option<PathBuf> {
    resources.or_else(|| {
        NSBundle::mainBundle()
            .resourcePath()
            .map(|path| PathBuf::from(path.to_string()))
    })
}

pub fn start(data_dir: Option<&Path>, resources: Option<PathBuf>) {
    if MainThreadMarker::new().is_none() {
        let data_dir = data_dir.map(Path::to_path_buf);
        on_main(move || start(data_dir.as_deref(), resources));
        return;
    }
    let rules = resources_directory(resources).map(|dir| dir.join("ContentRules"));
    let base = with(|b| {
        b.configured = true;
        b.base = data_dir.map(|dir| dir.join(FOLDER));
        b.rules_directory = rules;
        b.base.clone()
    });
    prefetch_user_files(base);
}

fn load_settings(b: &mut Blocker) {
    if b.loaded_settings {
        return;
    }
    b.loaded_settings = true;
    if let Some(base) = &b.base {
        b.settings = read_settings(base);
    }
}

fn begin() {
    let fresh = with(|b| {
        if b.began || !b.configured {
            return false;
        }
        b.began = true;
        let Some(files) = b.user_files.take() else {
            b.begin_waiting = true;
            return false;
        };
        finish_begin(b, files);
        true
    });
    if fresh {
        reselect();
    }
}

fn finish_begin(b: &mut Blocker, files: UserFiles) {
    load_settings(b);
    b.compile_guard = compile_guard::Guard::new(files.compile_marker);
    b.bundled = b.rules_directory.as_deref().and_then(Bundled::read);
    if b.base.is_some() {
        if !b.user_edited {
            b.user = files.user;
            b.rejected_user = files.rejected;
        }
        if let Some(message) = user_filters::rejection_message(&b.user, b.rejected_user.as_ref()) {
            b.last_error = Some(message);
        }
    }
    b.store = b
        .base
        .as_ref()
        .and_then(|base| compiling::open_store(&base.join("Store")));
}

pub fn attach(controller: &WKUserContentController) {
    begin();
    with(|b| {
        b.applied
            .retain(|applied| applied.controller.load().is_some());
        if !b
            .applied
            .iter()
            .any(|applied| applied.controller.load().is_some_and(|c| &*c == controller))
        {
            b.applied.push(Applied {
                controller: Weak::from(controller),
                key: String::new(),
                lists: Vec::new(),
            });
        }
        b.scripts.attach(controller);
    });
    apply_all();
}

pub fn strict_blocks(url: &str, initiator: Option<&str>, store: &str) -> bool {
    with(|b| {
        let host = host_of(url);
        if !b.settings.enabled
            || host.is_empty()
            || b.strict_passes
                .get(store)
                .is_some_and(|hosts| hosts.contains(&host))
            || trusted(&b.settings, &host)
        {
            return false;
        }
        if b.user
            .strict_allow_hosts
            .iter()
            .any(|domain| content_rules::covers(domain, &host))
        {
            return false;
        }
        if b.user
            .strict_hosts
            .iter()
            .any(|domain| content_rules::covers(domain, &host))
        {
            return true;
        }
        b.active
            .as_ref()
            .is_some_and(|extras| extras.strict.blocks(url, initiator))
    })
}

pub fn pass_strict(url: &str, store: &str) {
    let host = host_of(url);
    if host.is_empty() {
        return;
    }
    with(|b| {
        b.strict_passes
            .entry(store.to_owned())
            .or_default()
            .insert(host);
    });
}

pub fn forget_strict_passes(store: &str) {
    with(|b| b.strict_passes.remove(store));
}

pub fn configure(preferences: &WKWebpagePreferences, url: &str) -> bool {
    let responds: bool =
        unsafe { msg_send![preferences, respondsToSelector: sel!(_setContentBlockersEnabled:)] };
    if !responds {
        return false;
    }
    let exempt = host_trusted(&host_of(url));
    let value = NSNumber::new_bool(!exempt);
    let name = NSString::from_str("contentBlockersEnabled");
    let _: () = unsafe { msg_send![preferences, setValue: &*value, forKey: &*name] };
    exempt
}

pub fn host_trusted(host: &str) -> bool {
    with(|b| {
        load_settings(b);
        trusted(&b.settings, &host.to_lowercase())
    })
}

pub fn is_filtering() -> bool {
    with(|b| b.settings.enabled && !b.lists.is_empty())
}

pub fn when_ready(seconds: f64, then: Box<dyn FnOnce()>) {
    begin();
    if with(|b| (b.ready && b.extras_ready) || !b.configured) {
        then();
        return;
    }
    let once: Waiter = Rc::new(RefCell::new(Some(then)));
    with(|b| b.waiters.push(once.clone()));
    let later = SendBox(once);
    on_main_after(seconds, move || {
        let later = later;
        let run = later.0.borrow_mut().take();
        if let Some(run) = run {
            run();
        }
    });
}

pub fn loads_waiting() -> usize {
    with(|b| {
        b.waiters
            .iter()
            .filter(|waiter| waiter.borrow().is_some())
            .count()
    })
}

pub fn state() -> Value {
    with(|b| {
        json!({
            "ready": b.ready,
            "enabled": b.settings.enabled,
            "lists": b.lists.len(),
            "key": b.lists_key,
            "loading": b.loading_key,
            "rulesets": wanted_rulesets(b.bundled.as_ref(), &b.settings),
            "allowedHosts": b.settings.allowed_hosts,
            "compileMs": b.last_compile_ms,
            "helperLists": helper::stored_lists(),
            "error": b.last_error,
            "version": b.bundled.as_ref().map(|x| x.version.clone()).unwrap_or_default(),
            "strictHosts": b.active.as_ref().map_or(0, |e| e.strict.host_count()),
            "strictRules": b.active.as_ref().map_or(0, |e| e.strict.rules.len()),
            "strictPasses": b.strict_passes.values().map(HashSet::len).sum::<usize>(),
            "scripted": b.active.as_ref().map_or(0, |e| e.index.selector_count()),
            "scriptletBytes": b.scripts.scriptlet_bytes,
            "cosmeticLookups": b.scripts.counts().0,
            "cosmeticApplied": b.scripts.counts().1,
            "extrasMs": b.active.as_ref().map_or(0.0, |e| e.load_ms),
            "extrasReady": b.extras_ready,
        })
    })
}

pub fn settings_changed(info: Value) {
    if MainThreadMarker::new().is_none() {
        on_main(move || settings_changed(info));
        return;
    }
    let changed = with(|b| {
        load_settings(b);
        let next = note_change(&b.settings, &info);
        if next == b.settings {
            return None;
        }
        b.settings = next.clone();
        Some((next, b.began))
    });
    let Some((next, began)) = changed else {
        return;
    };
    save_settings(next);
    if began {
        reselect();
        apply_all();
    }
}

fn mark_ready() {
    let first = with(|b| {
        let first = !b.ready;
        b.ready = true;
        first
    });
    if first {
        flush_waiters();
    }
}

fn finish_extras() {
    let first = with(|b| {
        let first = !b.extras_ready;
        b.extras_ready = true;
        first
    });
    if first {
        flush_waiters();
    }
}

fn flush_waiters() {
    let waiters = with(|b| {
        if !(b.ready && b.extras_ready) {
            return Vec::new();
        }
        std::mem::take(&mut b.waiters)
    });
    for waiter in waiters {
        let run = waiter.borrow_mut().take();
        if let Some(run) = run {
            run();
        }
    }
}

fn refresh_extras() {
    enum Step {
        Done,
        Load(
            Vec<String>,
            PathBuf,
            HashMap<String, Vec<String>>,
            String,
            String,
        ),
    }
    let step = with(|b| {
        let rulesets = if b.settings.enabled {
            wanted_rulesets(b.bundled.as_ref(), &b.settings)
        } else {
            Vec::new()
        };
        let trusted_hosts = b.settings.allowed_hosts.clone();
        let digest = b
            .bundled
            .as_ref()
            .and_then(|x| x.digest.clone())
            .unwrap_or_default();
        let user_digest = if b.settings.enabled {
            b.user.digest.clone()
        } else {
            String::new()
        };
        let key = [
            rulesets.join(","),
            trusted_hosts.join(","),
            user_digest,
            digest,
        ]
        .join("|");
        if b.settings.enabled {
            super::extras::set_user_part(
                b.user.hide.clone().into_iter().collect(),
                b.user.unhide.clone().into_iter().collect(),
            );
        } else {
            super::extras::set_user_part(HashMap::new(), HashMap::new());
        }
        if key == b.extras_key {
            return None;
        }
        b.extras_key = key.clone();
        let (Some(directory), Some(bundled), true) = (
            b.rules_directory.clone(),
            b.bundled.clone(),
            b.settings.enabled,
        ) else {
            b.active = None;
            b.scripts.update(None, None, &[], &key);
            return Some(Step::Done);
        };
        if let Some(extras) = b.extras.clone().filter(|e| e.rulesets == rulesets) {
            b.active = Some(extras.clone());
            b.scripts.update(
                extras.sources.as_ref(),
                Some(extras.index.clone()),
                &trusted_hosts,
                &key,
            );
            return Some(Step::Done);
        }
        let worlds = bundled
            .rulesets
            .iter()
            .map(|r| (r.id.clone(), r.scriptlets.clone().unwrap_or_default()))
            .collect();
        Some(Step::Load(
            rulesets,
            directory,
            worlds,
            bundled.scriptlet_secret.unwrap_or_default(),
            key,
        ))
    });
    match step {
        None => {}
        Some(Step::Done) => finish_extras(),
        Some(Step::Load(rulesets, directory, worlds, secret, key)) => {
            std::thread::spawn(move || {
                let started = Instant::now();
                let strict = StrictBlock::load(&rulesets, &directory);
                let index = Arc::new(CosmeticIndex::load(&rulesets, &directory));
                let sources = ScriptletSources::load(&rulesets, &worlds, &secret, &directory);
                let made = Extras {
                    rulesets,
                    strict,
                    index,
                    sources,
                    load_ms: started.elapsed().as_secs_f64() * 1000.0,
                };
                on_main(move || {
                    let installed = with(|b| {
                        if key != b.extras_key {
                            return false;
                        }
                        log::info!(
                            "[blocker] WebKit strict blocking ({} hosts, {} rules), {} scripted selectors and scriptlets loaded in {:.0} ms",
                            made.strict.host_count(),
                            made.strict.rules.len(),
                            made.index.selector_count(),
                            made.load_ms
                        );
                        let extras = Rc::new(made);
                        b.extras = Some(extras.clone());
                        b.active = Some(extras.clone());
                        let trusted_hosts = b.settings.allowed_hosts.clone();
                        b.scripts.update(
                            extras.sources.as_ref(),
                            Some(extras.index.clone()),
                            &trusted_hosts,
                            &key,
                        );
                        true
                    });
                    if installed {
                        finish_extras();
                    }
                });
            });
        }
    }
}

fn reselect() {
    if with(|b| b.begin_waiting) {
        return;
    }
    refresh_extras();
    let (next, rulesets, wanted) = with(|b| {
        let rulesets = if b.settings.enabled {
            wanted_rulesets(b.bundled.as_ref(), &b.settings)
        } else {
            Vec::new()
        };
        b.desired_key = if rulesets.is_empty() || b.store.is_none() {
            String::new()
        } else {
            key_by_rules(b, &rulesets)
        };
        if b.desired_key.is_empty() {
            b.failed_key = None;
        }
        if b.desired_key == b.lists_key {
            b.last_error = user_filters::rejection_message(&b.user, b.rejected_user.as_ref());
        }
        let in_use: Vec<String> = b
            .lists
            .iter()
            .map(|list| unsafe { list.identifier() }.to_string())
            .collect();
        let names = names(b, &rulesets, &b.desired_key);
        b.compile_guard.renamed(&names[1], &names[0]);
        let next = rule_key::next(
            &names,
            &b.lists_key,
            &in_use,
            b.loading_key.is_some(),
            b.failed_key.as_deref(),
        );
        (next, rulesets, b.desired_key.clone())
    });
    match next {
        Next::Ready => {
            apply_all();
            mark_ready();
        }
        Next::Clear => install(String::new(), Vec::new()),
        Next::Load => load(rulesets, wanted),
        Next::Wait => {}
    }
}

fn key_by_rules(b: &Blocker, rulesets: &[String]) -> String {
    key(
        b.bundled.as_ref(),
        rulesets,
        rule_key::user_key(&b.user, b.rejected_user.as_ref()).as_deref(),
    )
}

fn names(b: &Blocker, rulesets: &[String], by_rules: &str) -> [String; 2] {
    let by_text = rule_key::text_key(&b.user, b.rejected_user.as_ref())
        .map(|digest| key(b.bundled.as_ref(), rulesets, Some(digest)));
    let by_rules = by_rules.to_owned();
    [by_rules.clone(), by_text.unwrap_or(by_rules)]
}

fn store() -> Option<Retained<WKContentRuleListStore>> {
    with(|b| b.store.clone())
}

fn strings_of(array: *mut NSArray<NSString>) -> Vec<String> {
    let Some(array) = (unsafe { array.as_ref() }) else {
        return Vec::new();
    };
    array.iter().map(|s| s.to_string()).collect()
}

fn load(rulesets: Vec<String>, wanted: String) {
    let Some(store) = store() else {
        return;
    };
    with(|b| b.loading_key = Some(wanted.clone()));
    let handler = RcBlock::new(move |found: *mut NSArray<NSString>| {
        let available = strings_of(found);
        let current = with(|b| b.desired_key.clone());
        if wanted != current {
            with(|b| b.loading_key = None);
            reselect();
            return;
        }
        let names = with(|b| names(b, &rulesets, &wanted));
        match rule_key::stored_set(&names, &available) {
            Some(expected) => look_up(expected, wanted.clone(), rulesets.clone()),
            None => compile(rulesets.clone(), wanted.clone()),
        }
    });
    unsafe { store.getAvailableContentRuleListIdentifiers(Some(&handler)) };
}

fn look_up(identifiers: Vec<String>, wanted: String, rulesets: Vec<String>) {
    let Some(store) = store() else {
        return;
    };
    let total = identifiers.len();
    let gather = Gather::new(total);
    for (index, identifier) in identifiers.iter().enumerate() {
        let gather = gather.clone();
        let wanted = wanted.clone();
        let rulesets = rulesets.clone();
        let handler = RcBlock::new(move |list: *mut WKContentRuleList, _: *mut NSError| {
            let done = {
                let mut g = gather.borrow_mut();
                match unsafe { Retained::retain(list) } {
                    Some(list) => {
                        g.found.insert(index, list);
                    }
                    None => g.failure = Some(compiling::Failure::Refused("missing".into())),
                }
                g.left -= 1;
                g.left == 0
            };
            if !done {
                return;
            }
            let (failed, lists) = {
                let mut g = gather.borrow_mut();
                let lists: Vec<_> = (0..total).filter_map(|i| g.found.remove(&i)).collect();
                (g.failure.is_some(), lists)
            };
            if failed {
                compile(rulesets.clone(), wanted.clone());
            } else {
                finish_loading(wanted.clone(), Some(lists));
            }
        });
        unsafe {
            store.lookUpContentRuleListForIdentifier_completionHandler(
                Some(&NSString::from_str(identifier)),
                Some(&handler),
            )
        };
    }
}

fn compile(rulesets: Vec<String>, wanted: String) {
    if with(|b| b.desired_key != wanted) {
        with(|b| b.loading_key = None);
        reselect();
        return;
    }
    let (Some(_), Some(directory)) = (store(), with(|b| b.rules_directory.clone())) else {
        finish_loading(wanted, None);
        return;
    };
    let started = Instant::now();
    let user = with(|b| rule_key::user_rules(&b.user, b.rejected_user.as_ref()));
    let carried = crate::counted::carried();
    std::thread::spawn(move || {
        let _counting = carried.enter();
        let encoded = assemble(&rulesets, &directory, &user);
        on_main(move || compile_lists(rulesets, wanted, encoded, started, user));
    });
}

fn compile_again(rulesets: Vec<String>, wanted: String) {
    app_compile_ended(&wanted);
    let ended = with(|b| {
        b.helper_ends = compile_guard::next_attempt(b.helper_ends.as_ref(), &wanted);
        b.helper_ends.as_ref().map(|ends| ends.attempts)
    });
    let given_up = ended.is_none_or(|ended| ended >= compile_guard::MOST_UNFINISHED_ATTEMPTS);
    if given_up && with(|b| b.desired_key == wanted) {
        with(|b| b.last_error = Some(compiling::Failure::Ended.to_string()));
        finish_loading(wanted, None);
        return;
    }
    compile(rulesets, wanted);
}

fn rules_loaded(wanted: &str) {
    if with(|b| b.compile_guard.finished(wanted)) {
        remove_marker();
    }
}

fn app_compile_ended(wanted: &str) {
    if with(|b| b.compile_guard.ended(wanted)) {
        remove_marker();
    }
}

fn remove_stale(current: BTreeSet<String>, previous: String) {
    let Some(store) = store() else {
        return;
    };
    let handler = RcBlock::new(move |found: *mut NSArray<NSString>| {
        remove_lists(&stale(&strings_of(found), &current, &previous));
    });
    unsafe { store.getAvailableContentRuleListIdentifiers(Some(&handler)) };
}

fn remove_lists(identifiers: &[String]) {
    let Some(store) = store() else {
        return;
    };
    for identifier in identifiers {
        let done = RcBlock::new(|_: *mut NSError| {});
        unsafe {
            store.removeContentRuleListForIdentifier_completionHandler(
                Some(&NSString::from_str(identifier)),
                Some(&done),
            )
        };
    }
}

fn finish_loading(wanted: String, made: Option<Vec<Retained<WKContentRuleList>>>) {
    if made.is_some() {
        rules_loaded(&wanted);
    }
    let install_now = with(|b| {
        b.loading_key = None;
        if made.is_none() {
            b.failed_key = Some(wanted.clone());
        } else {
            b.helper_ends = None;
        }
        wanted == b.desired_key
    });
    if let (Some(made), true) = (made, install_now) {
        install(wanted, made);
    }
    reselect();
}

fn install(key: String, made: Vec<Retained<WKContentRuleList>>) {
    with(|b| {
        b.last_error = user_filters::rejection_message(&b.user, b.rejected_user.as_ref());
        if !key.is_empty() {
            b.loaded_key.clone_from(&key);
        }
        b.lists_key = key;
        b.lists = made;
    });
    apply_all();
    mark_ready();
}

fn apply_all() {
    let plan: Vec<ApplyStep> = with(|b| {
        let want = if b.settings.enabled && !b.lists.is_empty() {
            b.lists_key.clone()
        } else {
            String::new()
        };
        let adding = if want.is_empty() {
            Vec::new()
        } else {
            b.lists.clone()
        };
        b.applied
            .retain(|applied| applied.controller.load().is_some());
        b.applied
            .iter_mut()
            .filter(|applied| applied.key != want)
            .filter_map(|applied| {
                let controller = applied.controller.load()?;
                let removing = std::mem::replace(&mut applied.lists, adding.clone());
                applied.key = want.clone();
                Some((controller, removing, adding.clone()))
            })
            .collect()
    });
    for (controller, removing, adding) in plan {
        for list in &removing {
            unsafe { controller.removeContentRuleList(list) };
        }
        for list in &adding {
            unsafe { controller.addContentRuleList(list) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed(url: &str, store: &str) -> bool {
        with(|b| {
            b.strict_passes
                .get(store)
                .is_some_and(|hosts| hosts.contains(&host_of(url)))
        })
    }

    #[test]
    fn only_an_edit_of_the_network_rules_asks_for_other_lists() {
        let rulesets = ["easylist".to_owned()];
        let asked = |text: &str| {
            with(|b| {
                b.user = user_filters::parse(text);
                key_by_rules(b, &rulesets)
            })
        };
        let first = asked("||ads.example^\n@@||cdn.example^");
        for same in [
            "||ads.example^\n@@||cdn.example^\n! a note",
            "||ads.example^\nnews.example##.promo\n@@||cdn.example^",
        ] {
            assert_eq!(asked(same), first, "{same:?}");
        }
        for other in [
            "||ads.example^",
            "||ads.example^\n@@||cdn.example^\n||new.example^",
        ] {
            assert_ne!(asked(other), first, "{other:?}");
        }
    }

    #[test]
    fn ending_a_private_session_forgets_the_sites_proceed_let_through() {
        let url = "https://strict.example/page";
        pass_strict(url, "private@ending");
        pass_strict(url, "ending");
        crate::page::end_private_session("ending");
        assert!(!passed(url, "private@ending"));
        assert!(passed(url, "ending"));
    }
}
