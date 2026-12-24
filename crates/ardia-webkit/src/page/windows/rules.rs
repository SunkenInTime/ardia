use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::WebResourceRequestedEventHandler;
use windows::core::{HSTRING, Interface as _};

use super::{Live, PAGES, Page};
use crate::site_settings::{SitePolicy, is_private, origin_of, policy};

const LONGEST_WAIT_MS: u32 = 1500;

type Loader = Rc<dyn Fn(String, String, Box<dyn FnOnce() + Send>)>;

thread_local! {
    static LOADER: RefCell<Option<Loader>> = const { RefCell::new(None) };
    static WAITING: RefCell<HashMap<u64, Box<dyn FnOnce()>>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

pub fn load_site_rules_with(loader: impl Fn(String, String, Box<dyn FnOnce() + Send>) + 'static) {
    LOADER.with_borrow_mut(|slot| *slot = Some(Rc::new(loader)));
}

fn finish(id: u64) {
    if let Some(then) = WAITING.with_borrow_mut(|waiting| waiting.remove(&id)) {
        then();
    }
}

fn when_known(profile: &str, url: &str, then: impl FnOnce() + 'static) {
    let loader = LOADER.with_borrow(Clone::clone);
    let (Some(loader), Some(origin)) = (loader.filter(|_| !is_private(profile)), origin_of(url))
    else {
        return then();
    };
    let id = NEXT.get();
    NEXT.set(id + 1);
    WAITING.with_borrow_mut(|waiting| waiting.insert(id, Box::new(then)));
    super::jobs::after(LONGEST_WAIT_MS, move || finish(id));
    loader(profile.to_owned(), origin, Box::new(move || finish(id)));
}

impl Page {
    pub(super) fn once_rules_known(self: &Rc<Self>, url: &str, then: impl FnOnce() + 'static) {
        when_known(&self.profile, url, then);
    }

    pub(super) fn follow_rules(self: &Rc<Self>, url: &str) {
        let Some(origin) = origin_of(url) else {
            self.apply_autoplay(&SitePolicy::default());
            return self.apply_rules(&SitePolicy::default());
        };
        let applied = policy(&self.profile, &origin);
        self.apply_rules(&applied);
        self.apply_autoplay(&applied);
        let me = Rc::downgrade(self);
        when_known(&self.profile, url, move || {
            let Some(page) = me.upgrade().filter(|page| !page.closed.get()) else {
                return;
            };
            let now = policy(&page.profile, &origin);
            let still_there = origin_of(&page.source()).as_deref() == Some(origin.as_str());
            if still_there {
                page.apply_autoplay(&now);
                page.stay_quiet();
            }
            if still_there && (now.javascript, now.images) != (applied.javascript, applied.images) {
                page.apply_rules(&now);
                if let Some(live) = page.live() {
                    let _ = unsafe { live.web.Reload() };
                }
            }
        });
    }

    fn apply_rules(self: &Rc<Self>, rules: &SitePolicy) {
        let Some(live) = self.live() else {
            return;
        };
        if self.scripts_off.replace(!rules.javascript) == rules.javascript
            && let Ok(settings) = unsafe { live.web.Settings() }
        {
            let _ = unsafe { settings.SetIsScriptEnabled(rules.javascript) };
        }
        let guarding = self.image_guard.get();
        match (rules.images, guarding) {
            (false, None) => self.image_guard.set(guard_images(&live)),
            (true, Some(token)) => {
                self.image_guard.set(None);
                stop_guarding(&live, token);
            }
            _ => {}
        }
    }
}

impl Page {
    fn apply_autoplay(self: &Rc<Self>, rules: &SitePolicy) {
        if let Some(live) = self.live() {
            super::bridge::keep_quiet(self, &live.web, rules.blocks_autoplay());
        }
    }

    pub(super) fn follow_autoplay_rule(self: &Rc<Self>, url: &str) {
        if let Some(origin) = origin_of(url) {
            self.apply_autoplay(&policy(&self.profile, &origin));
        }
    }

    pub(super) fn stay_quiet(&self) {
        if self.quiet.get()
            && let Some(tab) = self.tab.borrow().clone()
        {
            super::bridge::quiet_now(&tab);
        }
    }
}

pub fn follow_autoplay_rules() {
    let pages: Vec<Rc<Page>> = PAGES.with_borrow(|pages| pages.values().cloned().collect());
    for page in pages {
        let Some(origin) = origin_of(&page.source()) else {
            continue;
        };
        page.apply_autoplay(&policy(&page.profile, &origin));
        page.stay_quiet();
    }
}

const EVERYWHERE: &str = "*";

fn guard_images(live: &Live) -> Option<i64> {
    let all: ICoreWebView2_22 = live.web.cast().ok()?;
    let mut token = 0i64;
    unsafe {
        all.AddWebResourceRequestedFilterWithRequestSourceKinds(
            &HSTRING::from(EVERYWHERE),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        )
        .ok()?;
        live.web
            .add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut kind = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
                    args.ResourceContext(&mut kind)?;
                    if kind != COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE {
                        return Ok(());
                    }
                    super::runtime::with_environment(|environment| {
                        let refused = environment.CreateWebResourceResponse(
                            None,
                            403,
                            &HSTRING::from("Images are blocked on this site"),
                            &HSTRING::new(),
                        )?;
                        args.SetResponse(&refused)
                    })
                    .unwrap_or(Ok(()))
                })),
                &mut token,
            )
            .ok()?;
    }
    Some(token)
}

fn stop_guarding(live: &Live, token: i64) {
    unsafe {
        let _ = live.web.remove_WebResourceRequested(token);
        if let Ok(all) = live.web.cast::<ICoreWebView2_22>() {
            let _ = all.RemoveWebResourceRequestedFilterWithRequestSourceKinds(
                &HSTRING::from(EVERYWHERE),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_waits_for_its_sites_rules_once_and_only_when_someone_can_load_them() {
        let ran = Rc::new(Cell::new(0));
        let count = |ran: &Rc<Cell<i32>>| {
            let ran = ran.clone();
            move || ran.set(ran.get() + 1)
        };
        when_known("Default", "https://a.test/x", count(&ran));
        assert_eq!(ran.get(), 1, "nothing loads rules yet");

        type Asked = Vec<(String, String, Box<dyn FnOnce() + Send>)>;
        let asked: Rc<RefCell<Asked>> = Rc::default();
        let asks = asked.clone();
        load_site_rules_with(move |profile, origin, done| {
            asks.borrow_mut().push((profile, origin, done));
        });
        when_known("Default", "https://a.test:8443/x", count(&ran));
        assert_eq!(ran.get(), 1);
        let (profile, origin, done) = asked.borrow_mut().pop().unwrap();
        assert_eq!(
            (profile.as_str(), origin.as_str()),
            ("Default", "https://a.test:8443")
        );
        done();
        assert_eq!(ran.get(), 2);
        when_known("private@Default", "https://a.test/x", count(&ran));
        when_known("Default", "about:blank", count(&ran));
        assert_eq!(ran.get(), 4);
        assert!(asked.borrow().is_empty());
        LOADER.with_borrow_mut(Option::take);
    }
}
