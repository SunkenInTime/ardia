use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{SetPermissionStateCompletedHandler, WebResourceRequestedEventHandler};
use windows::core::{HSTRING, Interface as _};

use super::{Live, PAGES, Page};
use crate::site_settings::{Autoplay, SitePolicy, is_private, origin_of, policy};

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
            return self.apply_rules(&SitePolicy::default());
        };
        let applied = policy(&self.profile, &origin);
        self.apply_rules(&applied);
        self.apply_autoplay(&origin, &applied);
        let me = Rc::downgrade(self);
        when_known(&self.profile, url, move || {
            let Some(page) = me.upgrade().filter(|page| !page.closed.get()) else {
                return;
            };
            let now = policy(&page.profile, &origin);
            let still_there = origin_of(&page.source()).as_deref() == Some(origin.as_str());
            page.apply_autoplay(&origin, &now);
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
    fn apply_autoplay(&self, origin: &str, rules: &SitePolicy) {
        let state = if rules.blocks_autoplay() {
            COREWEBVIEW2_PERMISSION_STATE_DENY
        } else if rules.autoplay == Some(Autoplay::Allow) {
            COREWEBVIEW2_PERMISSION_STATE_ALLOW
        } else {
            COREWEBVIEW2_PERMISSION_STATE_DEFAULT
        };
        let Some(live) = self.live() else {
            return;
        };
        let set = || unsafe {
            live.web
                .cast::<ICoreWebView2_13>()?
                .Profile()?
                .cast::<ICoreWebView2Profile4>()?
                .SetPermissionState(
                    COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY,
                    &HSTRING::from(origin),
                    state,
                    &SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(()))),
                )
        };
        if let Err(problem) = set() {
            log::warn!("Edge can't follow a site's autoplay rule: {problem}");
        }
    }
}

pub fn follow_autoplay_rules() {
    let pages: Vec<Rc<Page>> = PAGES.with_borrow(|pages| pages.values().cloned().collect());
    for page in pages {
        if let Some(origin) = origin_of(&page.source()) {
            page.apply_autoplay(&origin, &policy(&page.profile, &origin));
        }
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
