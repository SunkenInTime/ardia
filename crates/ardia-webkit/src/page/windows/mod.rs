use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use ardia_engine::{NativeViewHandle, PageHole, Rect};
use ardia_state::TabId;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::take_pwstr;
use windows::Win32::Foundation::{HWND, RECT};
use windows::core::{BOOL, HSTRING, Interface as _, PWSTR};

use super::{
    Disposition, Evaluated, PageNote, PageSpec, PathBuf, Pictured, Rgba, bookmarklet_body,
    default_zoom, disposition, evaluate_body, page_message, popup_blocked, private_base,
    store_identifier, takes_bookmarklets, uuid_string,
};
use crate::{WebKitEvent, WebKitNavigation, WebKitSink, next_zoom};

#[cfg(any(test, feature = "test-hooks"))]
#[path = "../paint.rs"]
mod paint;

mod asks;
pub(crate) mod bridge;
mod commands;
mod events;
mod floating;
mod jobs;
mod menu;
mod past;
mod place;
mod rules;
mod runtime;
mod spelling;
mod window;

pub use asks::{forget_external_asks, resolve_external};
pub use commands::*;
pub use place::{is_in_fullscreen, shown_in_window};
pub(super) use rules::follow_autoplay_rules;

pub(super) mod presentation {
    pub(crate) use super::bridge;
    pub(crate) use super::commands::protocol;
    pub(crate) use super::commands::{open_developer_tools, print_page, save_page_as};
    pub(crate) use super::jobs::{after, off_the_main_thread};
    pub use super::menu::{
        action_command, answer_menu, lists, native_command, offers, responder_command,
    };
    #[cfg(any(test, feature = "test-hooks"))]
    pub use super::paint::PaintMark;
    pub use super::place::{Placed, draw_while_covered, place};
    pub use super::rules::load_site_rules_with;
    pub use super::runtime::available;
    pub(crate) use super::runtime::{blocker_page, open_webs, with_environment as reached};
    pub(crate) use super::runtime::{used_before, web_for_profile};
    pub use super::window::{PAGE_WINDOW_CLASS, route_keys_with};
    pub(crate) use super::{address, loading};
    pub use super::{page_frame, show_unpainted};
}

#[derive(Clone)]
struct Live {
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
}

struct Page {
    host: HWND,
    profile: String,
    private: bool,
    tab: RefCell<Option<TabId>>,
    sink: RefCell<Option<WebKitSink>>,
    generation: Cell<u64>,
    live: RefCell<Option<Live>>,
    starting: Cell<bool>,
    closed: Cell<bool>,
    wanted: RefCell<Option<String>>,
    provisional: RefCell<Option<String>>,
    committed: RefCell<String>,
    past: RefCell<past::Past>,
    scripts_off: Cell<bool>,
    image_guard: Cell<Option<i64>>,
    loading: Cell<bool>,
    documents: Cell<i32>,
    theme: RefCell<Option<String>>,
    zoom: Cell<f64>,
    follows_default_zoom: Cell<bool>,
    muted: Cell<bool>,
    backdrop: Cell<Option<Rgba>>,
    fullscreen: Cell<bool>,
    exit_waiters: RefCell<Vec<Box<dyn FnOnce() + Send>>>,
    finding: RefCell<String>,
    placed: RefCell<Option<Placed>>,
    owner: Cell<isize>,
    resting: Cell<bool>,
    quiet: Cell<bool>,
    quiet_script: RefCell<Option<String>>,
    focus_wanted: Cell<bool>,
    giving_focus: Cell<bool>,
    navigation_queued: Cell<bool>,
    navigation_asked: Cell<u64>,
    floating_asked: Cell<Option<floating::Asked>>,
    broken_certificate: Cell<bool>,
    mixed: Cell<bool>,
    certificate: RefCell<Option<serde_json::Value>>,
    prepared: Cell<bool>,
    when_prepared: RefCell<Vec<Box<dyn FnOnce()>>>,
}

use place::Placed;

thread_local! {
    static PAGES: RefCell<HashMap<TabId, Rc<Page>>> = RefCell::default();
    static HELD: RefCell<HashMap<String, Rc<Page>>> = RefCell::default();
    static BLOCKED: RefCell<HashMap<String, (TabId, String)>> = RefCell::default();
}

fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut value = PWSTR::null();
    match read(&mut value) {
        Ok(()) => take_pwstr(value),
        Err(_) => String::new(),
    }
}

fn flag(read: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> bool {
    let mut value = BOOL(0);
    read(&mut value).is_ok() && value.as_bool()
}

fn at_default_zoom(zoom: f64) -> bool {
    (zoom - default_zoom()).abs() < 0.001
}

fn page_of(tab: &TabId) -> Option<Rc<Page>> {
    PAGES.with_borrow(|pages| pages.get(tab).cloned())
}

fn live_of(tab: &TabId) -> Option<(Rc<Page>, Live)> {
    let page = page_of(tab)?;
    let live = page.live()?;
    Some((page, live))
}

impl Page {
    fn new(profile: String, private: bool, zoom: f64, muted: bool) -> Option<Rc<Self>> {
        let host = window::create()?;
        let page = Rc::new(Self {
            host,
            profile,
            private,
            tab: RefCell::default(),
            sink: RefCell::default(),
            generation: Cell::new(0),
            live: RefCell::default(),
            starting: Cell::new(false),
            closed: Cell::new(false),
            wanted: RefCell::default(),
            provisional: RefCell::default(),
            committed: RefCell::default(),
            past: RefCell::default(),
            scripts_off: Cell::new(false),
            image_guard: Cell::new(None),
            loading: Cell::new(false),
            documents: Cell::new(0),
            theme: RefCell::default(),
            zoom: Cell::new(zoom),
            follows_default_zoom: Cell::new(at_default_zoom(zoom)),
            muted: Cell::new(muted),
            backdrop: Cell::new(None),
            fullscreen: Cell::new(false),
            exit_waiters: RefCell::default(),
            finding: RefCell::default(),
            placed: RefCell::default(),
            owner: Cell::new(0),
            resting: Cell::new(false),
            quiet: Cell::new(false),
            quiet_script: RefCell::default(),
            focus_wanted: Cell::new(false),
            giving_focus: Cell::new(false),
            navigation_queued: Cell::new(false),
            navigation_asked: Cell::new(0),
            floating_asked: Cell::new(None),
            broken_certificate: Cell::new(false),
            mixed: Cell::new(false),
            certificate: RefCell::default(),
            prepared: Cell::new(false),
            when_prepared: RefCell::default(),
        });
        window::remember(&page);
        Some(page)
    }

    fn take_spec(&self, spec: &PageSpec) {
        *self.tab.borrow_mut() = Some(spec.tab.clone());
        *self.sink.borrow_mut() = Some(spec.sink.clone());
        self.generation.set(spec.generation);
        self.zoom.set(spec.zoom);
        self.follows_default_zoom.set(at_default_zoom(spec.zoom));
        self.muted.set(spec.muted);
        self.backdrop.set(spec.backdrop);
    }

    fn live(&self) -> Option<Live> {
        self.live.borrow().clone()
    }

    fn emit(&self, event: WebKitEvent) {
        let tab = self.tab.borrow().clone();
        let sink = self.sink.borrow().clone();
        if let (Some(tab), Some(sink)) = (tab, sink) {
            sink(tab, event);
        }
    }

    fn source(&self) -> String {
        self.live()
            .map(|live| text(|out| unsafe { live.web.Source(out) }))
            .unwrap_or_default()
    }

    fn start(self: &Rc<Self>) {
        if self.closed.get() || self.live.borrow().is_some() || self.starting.replace(true) {
            return;
        }
        let page = Rc::downgrade(self);
        runtime::controller(self.host, &self.profile, self.private, move |live| {
            let Some(page) = page.upgrade().filter(|page| !page.closed.get()) else {
                if let Some(live) = live {
                    jobs::after(0, move || {
                        let _ = unsafe { live.controller.Close() };
                    });
                }
                return;
            };
            page.starting.set(false);
            match live {
                Some(live) => page.went_live(live),
                None => page.emit(WebKitEvent::Crashed),
            }
        });
    }

    fn went_live(self: &Rc<Self>, live: Live) {
        events::connect(self, &live);
        *self.live.borrow_mut() = Some(live.clone());
        self.apply_backdrop();
        unsafe {
            let _ = live.controller.SetZoomFactor(self.zoom.get());
        }
        self.apply_mute();
        self.fit();
        let shown = self.placed.borrow().is_some();
        unsafe {
            let _ = live.controller.SetIsVisible(shown);
        }
        if self.focus_wanted.replace(false) {
            self.give_focus();
        }
    }

    fn channel_ready(self: &Rc<Self>) {
        let Some(live) = self.live() else {
            return;
        };
        let me = Rc::downgrade(self);
        crate::platform::content_rules::prepare(
            &self.profile,
            self.private,
            &live.web,
            Box::new(move || {
                if let Some(page) = me.upgrade().filter(|page| !page.closed.get()) {
                    page.may_load();
                }
            }),
        );
    }

    fn may_load(self: &Rc<Self>) {
        self.prepared.set(true);
        let wanted = self.wanted.borrow_mut().take();
        if let Some(url) = wanted {
            self.navigate(&url);
        }
        for then in self.when_prepared.take() {
            then();
        }
    }

    fn navigate(self: &Rc<Self>, url: &str) {
        if url.is_empty() {
            return;
        }
        let Some(live) = self.live().filter(|_| self.prepared.get()) else {
            *self.wanted.borrow_mut() = Some(url.to_owned());
            self.start();
            return;
        };
        let asked = self.navigation_asked.get().wrapping_add(1);
        self.navigation_asked.set(asked);
        let page = Rc::downgrade(self);
        let address = HSTRING::from(url);
        let going_to = url.to_owned();
        let proceed: crate::site_gate::Proceed = Box::new(move || {
            let current = move || {
                page.upgrade()
                    .filter(|page| !page.closed.get() && page.navigation_asked.get() == asked)
            };
            let Some(page) = current() else {
                return;
            };
            page.once_rules_known(&going_to.clone(), move || {
                let Some(page) = current() else {
                    return;
                };
                page.follow_autoplay_rule(&going_to);
                if let Err(problem) = unsafe { live.web.Navigate(&address) } {
                    log::debug!("a page in Edge couldn't start loading: {problem}");
                    page.emit(WebKitEvent::PendingLoadEnded);
                }
            });
        });
        let current = Some(self.committed.borrow().clone()).filter(|url| !url.is_empty());
        let owner = self
            .tab
            .borrow()
            .clone()
            .map(|tab| crate::site_gate::Owner {
                tab,
                generation: self.generation.get(),
            });
        if let Err(proceed) =
            crate::site_gate::hold(&self.profile, url, current.as_deref(), owner, proceed)
        {
            proceed();
        }
    }

    fn fit(&self) {
        let Some(live) = self.live() else {
            return;
        };
        let (width, height) = window::client_size(self.host);
        unsafe {
            let _ = live.controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            });
        }
    }

    fn apply_mute(&self) {
        if let Some(web) = self
            .live()
            .and_then(|live| live.web.cast::<ICoreWebView2_8>().ok())
        {
            let _ = unsafe { web.SetIsMuted(self.muted.get()) };
        }
    }

    fn apply_backdrop(&self) {
        const PAGE_WHITE: Rgba = Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        let color = if self.documents.get() > 0 {
            Some(PAGE_WHITE)
        } else {
            self.backdrop.get()
        };
        let (Some(color), Some(live)) = (color, self.live()) else {
            return;
        };
        if let Ok(controller) = live.controller.cast::<ICoreWebView2Controller2>() {
            let channel = |value: f64| (value * 255.0).round().clamp(0.0, 255.0) as u8;
            let _ = unsafe {
                controller.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 255,
                    R: channel(color.r),
                    G: channel(color.g),
                    B: channel(color.b),
                })
            };
        }
    }

    fn give_focus(&self) -> bool {
        let Some(live) = self.live() else {
            self.focus_wanted.set(true);
            return true;
        };
        self.giving_focus.set(true);
        let given = unsafe {
            live.controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
        }
        .is_ok();
        if !given {
            self.giving_focus.set(false);
        }
        given
    }

    fn close(&self) {
        if self.closed.replace(true) {
            return;
        }
        let live = self.live.borrow_mut().take();
        for waiter in self.exit_waiters.take() {
            waiter();
        }
        floating::opener_closed(self.host);
        window::retire(self.host, live);
    }
}

pub fn open(spec: PageSpec) -> Option<NativeViewHandle> {
    if let Some(page) = page_of(&spec.tab) {
        return Some(NativeViewHandle(page.host.0));
    }
    let page = Page::new(spec.profile.clone(), spec.private, spec.zoom, spec.muted)?;
    page.take_spec(&spec);
    page.restore_past(&spec);
    *page.wanted.borrow_mut() = Some(spec.url.clone()).filter(|url| !url.is_empty());
    let handle = NativeViewHandle(page.host.0);
    PAGES.with_borrow_mut(|pages| pages.insert(spec.tab.clone(), page.clone()));
    page.start();
    Some(handle)
}

pub fn adopt_held(held: &str, spec: PageSpec) -> Option<NativeViewHandle> {
    let page = HELD.with_borrow_mut(|pages| pages.remove(held))?;
    page.take_spec(&spec);
    page.apply_backdrop();
    page.apply_mute();
    PAGES.with_borrow_mut(|pages| pages.insert(spec.tab.clone(), page.clone()));
    page.queue_navigation();
    Some(NativeViewHandle(page.host.0))
}

pub fn drop_held(held: &str) {
    if let Some(page) = HELD.with_borrow_mut(|pages| pages.remove(held)) {
        page.close();
    }
}

pub fn holds(held: &str) -> bool {
    HELD.with_borrow(|pages| pages.contains_key(held))
}

pub fn held_in_store(held: &str, profile: &str, private: bool) -> bool {
    HELD.with_borrow(|pages| {
        pages
            .get(held)
            .is_some_and(|page| page.profile == profile && page.private == private)
    })
}

pub fn held_count() -> usize {
    HELD.with_borrow(HashMap::len)
}

pub fn closed_before_adoption(held: &str) -> bool {
    !holds(held)
}

pub fn has(tab: &TabId) -> bool {
    PAGES.with_borrow(|pages| pages.contains_key(tab))
}

pub fn count() -> usize {
    PAGES.with_borrow(HashMap::len)
}

pub fn close(tab: &TabId) {
    let page = PAGES.with_borrow_mut(|pages| pages.remove(tab));
    if let Some(page) = page {
        page.close();
    }
    BLOCKED.with_borrow_mut(|asks| asks.retain(|_, (from, _)| from != tab));
    crate::page_events::forget_security(tab);
    menu::forget(tab);
    asks::forget_external_asks(tab);
    bridge::forget_frames(tab);
    crate::permissions::drop_tab(tab);
}

pub fn view(_: &TabId) -> Option<NativeViewHandle> {
    None
}

pub fn leave(_: &TabId) -> Option<u64> {
    None
}

pub fn close_left(_: u64) {}

pub fn is_capturing(tab: &TabId) -> bool {
    page_of(tab)
        .and_then(|page| crate::site_settings::origin_of(&page.committed.borrow()))
        .is_some_and(|origin| crate::permissions::may_capture(tab, &origin))
}

pub fn hold_retiring(tab: &TabId) -> Option<NativeViewHandle> {
    close(tab);
    None
}

pub fn retiring_view(_: &TabId) -> Option<NativeViewHandle> {
    None
}

pub fn retiring_tabs() -> Vec<TabId> {
    Vec::new()
}

pub fn release_retiring(_: &TabId) {}

pub fn show_unpainted(_: &TabId) {}

pub fn page_frame(_: &TabId) -> Option<ardia_engine::PageFrame> {
    None
}

pub fn recolor_backdrop(tab: &TabId, color: Rgba) {
    if let Some(page) = page_of(tab)
        && page.backdrop.replace(Some(color)) != Some(color)
    {
        page.apply_backdrop();
    }
}

pub(crate) fn address(tab: &TabId) -> Option<String> {
    let url = page_of(tab)?.source();
    (!url.is_empty()).then_some(url)
}

pub(crate) fn loading(tab: &TabId) -> bool {
    page_of(tab).is_some_and(|page| page.loading.get())
}

pub fn generation(tab: &TabId) -> Option<u64> {
    page_of(tab).map(|page| page.generation.get())
}

pub fn profile_of(tab: &TabId) -> Option<String> {
    page_of(tab).map(|page| page.profile.clone())
}

pub fn document_count(tab: &TabId) -> i32 {
    page_of(tab).map_or(0, |page| page.documents.get())
}

pub fn pages_before(tab: &TabId) -> Vec<String> {
    page_of(tab).map_or_else(Vec::new, |page| page.past.borrow().before())
}

pub fn committed_document(tab: &TabId) -> Option<(i32, String)> {
    let page = page_of(tab)?;
    let count = page.documents.get();
    let origin = crate::site_settings::origin_of(&page.committed.borrow())?;
    (count > 0).then_some((count, origin))
}

pub fn live_tab_for(profile: &str, origin: Option<&str>) -> Option<(TabId, WebKitSink)> {
    PAGES.with_borrow(|pages| {
        pages.iter().find_map(|(tab, page)| {
            let here = crate::site_settings::origin_of(&page.committed.borrow());
            let fits = page.profile == profile
                && origin.is_none_or(|origin| here.as_deref() == Some(origin));
            let sink = page.sink.borrow().clone()?;
            fits.then(|| (tab.clone(), sink))
        })
    })
}

pub fn end_private_session(base_profile: &str) {
    let ended: Vec<TabId> = PAGES.with_borrow(|pages| {
        pages
            .iter()
            .filter(|(_, page)| page.private && private_base(&page.profile) == base_profile)
            .map(|(tab, _)| tab.clone())
            .collect()
    });
    for tab in ended {
        close(&tab);
    }
}

pub fn popup_decisions_waiting() -> usize {
    0
}

pub fn open_blocked(tab: &TabId, id: &str, _: bool) -> bool {
    let Some((from, url)) = BLOCKED.with_borrow_mut(|asks| asks.remove(id)) else {
        return false;
    };
    if from != *tab {
        return false;
    }
    let Some(page) = page_of(tab) else {
        return false;
    };
    page.emit(WebKitEvent::OpenUrl {
        url,
        background: false,
    });
    true
}

pub fn set_history_dir(dir: Option<PathBuf>) {
    past::keep_in(dir.as_deref().map(runtime::folder_beside).as_deref());
    runtime::set_folder(dir);
}

pub fn flush_history() {}

pub fn capture_history() {}

pub fn copy_history(copy: &TabId, source: &TabId, profile: &str) {
    past::copy(copy, source, profile);
}

pub fn keep_copied_history(_: impl Fn(&TabId) -> bool) {}

pub fn close_main_pump() {
    crate::site_gate::drain_on_exit();
    let pages: Vec<Rc<Page>> = PAGES
        .with_borrow_mut(std::mem::take)
        .into_values()
        .chain(HELD.with_borrow_mut(std::mem::take).into_values())
        .collect();
    for page in pages {
        page.close();
    }
    jobs::run_all_now();
    runtime::close();
}

pub fn history_save_scheduled(_: &TabId) -> bool {
    false
}

pub fn history_saved_by(_: std::time::Instant) -> ardia_state::settled::Settled {
    ardia_state::settled::Settled::DONE
}

pub(super) fn apply_fraud_warnings(on: bool) {
    let pages: Vec<Rc<Page>> = PAGES.with_borrow(|pages| pages.values().cloned().collect());
    for live in pages.iter().filter_map(|page| page.live()) {
        runtime::set_fraud_warnings(&live.web, on);
    }
}

pub(super) fn follow_default_zoom(zoom: f64) {
    let tabs: Vec<(TabId, Rc<Page>)> = PAGES.with_borrow(|pages| {
        pages
            .iter()
            .map(|(tab, page)| (tab.clone(), page.clone()))
            .collect()
    });
    for (tab, page) in tabs {
        if page.follows_default_zoom.get() {
            set_zoom(&tab, zoom);
            page.follows_default_zoom.set(true);
            page.emit(WebKitEvent::Zoom(zoom));
        }
    }
}
