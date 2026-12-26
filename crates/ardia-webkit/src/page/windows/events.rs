use std::rc::{Rc, Weak};

use ardia_engine::{KeyEvent, KeyEventKind, Modifiers};
use webview2_com::DownloadStartingEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, ContainsFullScreenElementChangedEventHandler,
    ContentLoadingEventHandler, DOMContentLoadedEventHandler, DocumentTitleChangedEventHandler,
    FaviconChangedEventHandler, FocusChangedEventHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, ProcessFailedEventHandler,
    SourceChangedEventHandler, WindowCloseRequestedEventHandler, ZoomFactorChangedEventHandler,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MBUTTON, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP};
use windows::core::Interface as _;

use super::{
    BLOCKED, Disposition, HELD, Live, Page, PageNote, WebKitEvent, WebKitNavigation, disposition,
    flag, page_message, popup_blocked, text, window,
};
use crate::page_events::PageEvent;

const STARTED: f64 = 0.1;
const LOADING_CONTENT: f64 = 0.5;
const READ: f64 = 0.8;

fn with(page: &Weak<Page>, run: impl FnOnce(&Rc<Page>)) -> windows::core::Result<()> {
    if let Some(page) = page.upgrade().filter(|page| !page.closed.get()) {
        run(&page);
    }
    Ok(())
}

pub(super) fn connect(page: &Rc<Page>, live: &Live) {
    if let Err(problem) = unsafe { listen(page, live) } {
        log::warn!("a page in Edge can't report everything it does: {problem}");
    }
    for listened in unsafe {
        [
            super::menu::listen(page, &live.web),
            super::asks::listen(page, &live.web),
            listen_downloads(page, &live.web),
        ]
    } {
        if let Err(problem) = listened {
            log::warn!("a page in Edge can't ask Ardia everything: {problem}");
        }
    }
    let me = Rc::downgrade(page);
    let opened = super::bridge::connect(page, &live.web, move || {
        if let Some(page) = me.upgrade().filter(|page| !page.closed.get()) {
            page.channel_ready();
        }
    });
    if let Err(problem) = opened {
        log::warn!("a page in Edge has no script channel: {problem}");
        page.channel_ready();
    }
}

unsafe fn listen_downloads(page: &Rc<Page>, web: &ICoreWebView2) -> windows::core::Result<()> {
    let me = Rc::downgrade(page);
    let mut token = 0i64;
    unsafe {
        web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(move |_, args| {
                match (me.upgrade(), args) {
                    (Some(page), Some(args)) => {
                        crate::platform::downloads::adopt(&args, &page.profile, page.private)
                    }
                    _ => Ok(()),
                }
            })),
            &mut token,
        )
    }
}

unsafe fn listen(page: &Rc<Page>, live: &Live) -> windows::core::Result<()> {
    let mut token = 0i64;
    let web = &live.web;
    let controller = &live.controller;
    unsafe {
        let me = Rc::downgrade(page);
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let url = text(|out| args.Uri(out));
                with(&me, |page| {
                    page.follow_rules(&url);
                    *page.provisional.borrow_mut() = Some(url);
                    page.loading.set(true);
                    page.emit(WebKitEvent::Progress(STARTED));
                    page.queue_navigation();
                })
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.add_ContentLoading(
            &ContentLoadingEventHandler::create(Box::new(move |_, _| {
                with(&me, |page| {
                    page.committed_document();
                    page.stay_quiet();
                    page.arrived();
                })
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |_, _| {
                with(&me, |page| {
                    *page.committed.borrow_mut() = page.source();
                    page.queue_navigation();
                })
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                with(&me, |page| {
                    page.read_past();
                    page.queue_navigation();
                })
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |_, _| {
                with(&me, |page| page.queue_navigation())
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                with(&me, |page| {
                    page.provisional.borrow_mut().take();
                    page.loading.set(false);
                    page.emit(WebKitEvent::Progress(1.0));
                    page.emit(WebKitEvent::PendingLoadEnded);
                    page.queue_navigation();
                })
            })),
            &mut token,
        )?;
        if let Ok(web) = web.cast::<ICoreWebView2_2>() {
            let me = Rc::downgrade(page);
            web.add_DOMContentLoaded(
                &DOMContentLoadedEventHandler::create(Box::new(move |_, _| {
                    with(&me, |page| page.emit(WebKitEvent::Progress(READ)))
                })),
                &mut token,
            )?;
        }
        if let Ok(web) = web.cast::<ICoreWebView2_8>() {
            let me = Rc::downgrade(page);
            web.add_IsDocumentPlayingAudioChanged(
                &IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |web, _| {
                    let audible = web
                        .and_then(|web| web.cast::<ICoreWebView2_8>().ok())
                        .is_some_and(|web| flag(|out| web.IsDocumentPlayingAudio(out)));
                    with(&me, |page| page.emit(WebKitEvent::Media { audible }))
                })),
                &mut token,
            )?;
        }
        if let Ok(web) = web.cast::<ICoreWebView2_15>() {
            let me = Rc::downgrade(page);
            web.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |web, _| {
                    let icon = web
                        .and_then(|web| web.cast::<ICoreWebView2_15>().ok())
                        .map(|web| text(|out| web.FaviconUri(out)))
                        .filter(|icon| ardia_engine::bridge_event::is_favicon_link(icon));
                    with(&me, |page| {
                        page.emit(WebKitEvent::Icons(icon.into_iter().collect()))
                    })
                })),
                &mut token,
            )?;
        }
        let me = Rc::downgrade(page);
        web.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |web, _| {
                let on = web.is_some_and(|web| flag(|out| web.ContainsFullScreenElement(out)));
                with(&me, |page| page.full_screen_became(on))
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                with(&me, |page| {
                    if super::floating::is(page) {
                        super::floating::close(page);
                    } else {
                        page.emit(WebKitEvent::WindowClose);
                    }
                })
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args {
                    args.ProcessFailedKind(&mut kind)?;
                }
                with(&me, |page| page.process_failed(kind))
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut answered = Ok(());
                with(&me, |page| answered = page.window_asked(&args))?;
                answered
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        controller.add_ZoomFactorChanged(
            &ZoomFactorChangedEventHandler::create(Box::new(move |controller, _| {
                let mut zoom = 1.0;
                if let Some(controller) = controller {
                    controller.ZoomFactor(&mut zoom)?;
                }
                with(&me, |page| {
                    if (page.zoom.replace(zoom) - zoom).abs() > 0.001 {
                        page.emit(WebKitEvent::Zoom(zoom));
                    }
                })
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                with(&me, |page| {
                    page.giving_focus.set(false);
                })
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                let mut key = 0u32;
                let mut detail = 0i32;
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
                args.KeyEventLParam(&mut detail)?;
                let message = match kind {
                    COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN => WM_KEYDOWN,
                    COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP => WM_KEYUP,
                    COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN => WM_SYSKEYDOWN,
                    _ => WM_SYSKEYUP,
                };
                let mut taken = false;
                with(&me, |page| {
                    taken = !super::floating::is(page)
                        && window::key_taken(page.host, message, key as usize, detail as isize)
                })?;
                if taken {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn unclaimed_key(data: &serde_json::Value) -> Option<KeyEvent> {
    let on = |name: &str| data.get(name).and_then(serde_json::Value::as_bool) == Some(true);
    let modifiers = [
        ("ctrl", Modifiers::CONTROL),
        ("alt", Modifiers::OPTION),
        ("shift", Modifiers::SHIFT),
        ("meta", Modifiers::COMMAND),
    ]
    .into_iter()
    .filter(|(name, _)| on(name))
    .fold(Modifiers::NONE, |held, (_, modifier)| held.union(modifier));
    let typed = data.get("key")?.as_str()?.to_owned();
    Some(KeyEvent {
        kind: KeyEventKind::Down,
        key_code: u16::try_from(data.get("code")?.as_u64()?).ok()?,
        characters: typed.clone(),
        characters_ignoring_modifiers: typed,
        modifiers,
        is_repeat: on("repeat"),
    })
}

fn held_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

impl Page {
    pub(super) fn took(&self, kind: &str, data: &serde_json::Value, main: bool) -> bool {
        match kind {
            "press" => self.emit(WebKitEvent::PersonInput),
            "windowsKey" => {
                let down = data.get("down").and_then(serde_json::Value::as_bool) == Some(true);
                let message = if down { WM_KEYDOWN } else { WM_KEYUP };
                window::key_taken(self.host, message, usize::from(VK_LWIN.0), 0);
            }
            "key" => {
                if let Some(key) = unclaimed_key(data) {
                    self.emit(WebKitEvent::UnclaimedKey(key));
                }
            }
            "theme" if main => {
                let told = serde_json::json!({ "kind": kind, "data": data });
                if let Some(PageNote::Theme(theme)) = page_message(&told) {
                    *self.theme.borrow_mut() = theme.map(|theme| theme.color);
                    self.queue_navigation();
                }
            }
            "floatingWindow" => self
                .floating_asked
                .set(Some(super::floating::Asked::from(data))),
            "theme" | "icons" => {}
            _ => return false,
        }
        true
    }

    fn committed_document(&self) {
        let url = self.source();
        *self.committed.borrow_mut() = url.clone();
        if let Some(origin) = crate::site_settings::origin_of(&url) {
            crate::site_data::note_ported_origin(&self.profile, &origin);
        }
        self.theme.borrow_mut().take();
        self.documents.set(self.documents.get().saturating_add(1));
        if let Some(tab) = self.tab.borrow().as_ref() {
            BLOCKED.with_borrow_mut(|asks| asks.retain(|_, (from, _)| from != tab));
        }
        self.apply_backdrop();
        self.emit(WebKitEvent::Committed {
            url,
            finished_pending: true,
        });
        self.emit(WebKitEvent::Progress(LOADING_CONTENT));
        self.tell_security();
        self.queue_navigation();
    }

    pub(super) fn queue_navigation(&self) {
        if !self.navigation_queued.replace(true) && !window::tell_navigation_soon(self.host) {
            self.tell_navigation();
        }
    }

    pub(super) fn tell_navigation(&self) {
        self.navigation_queued.set(false);
        let Some(live) = self.live() else {
            return;
        };
        let committed = self.committed.borrow().clone();
        let url = self
            .provisional
            .borrow()
            .clone()
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| committed.clone());
        self.emit(WebKitEvent::Navigation(WebKitNavigation {
            url,
            committed_url: committed,
            title: text(|out| unsafe { live.web.DocumentTitle(out) }),
            can_go_back: self.past.borrow().has_earlier()
                || flag(|out| unsafe { live.web.CanGoBack(out) }),
            can_go_forward: self.past.borrow().has_later()
                || flag(|out| unsafe { live.web.CanGoForward(out) }),
            loading: self.loading.get(),
            theme_color: self.theme.borrow().clone(),
        }));
    }

    fn full_screen_became(&self, on: bool) {
        if self.fullscreen.replace(on) != on {
            self.emit(WebKitEvent::Fullscreen(on));
        }
        if !on {
            for waiter in self.exit_waiters.take() {
                waiter();
            }
        }
    }

    fn process_failed(&self, kind: COREWEBVIEW2_PROCESS_FAILED_KIND) {
        match kind {
            COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => {
                let url = self.committed.borrow().clone();
                self.live.borrow_mut().take();
                *self.wanted.borrow_mut() = Some(url).filter(|url| !url.is_empty());
                self.emit(WebKitEvent::Crashed);
            }
            COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                self.emit(WebKitEvent::Crashed);
            }
            _ => log::info!("a helper process of a page in Edge ended"),
        }
    }

    fn window_asked(
        self: &Rc<Self>,
        args: &ICoreWebView2NewWindowRequestedEventArgs,
    ) -> windows::core::Result<()> {
        let url = text(|out| unsafe { args.Uri(out) });
        let sized = unsafe { args.WindowFeatures() }.is_ok_and(|features| {
            flag(|out| unsafe { features.HasSize(out) })
                || flag(|out| unsafe { features.HasPosition(out) })
        });
        let wanted = disposition(
            held_down(VK_CONTROL),
            held_down(VK_SHIFT),
            held_down(VK_MBUTTON),
            sized,
        );
        unsafe { args.SetHandled(true) }?;
        if let Some(size) = self.floats(&url) {
            return self.open_floating(args, size);
        }
        let asking = crate::site_settings::origin_of(&self.committed.borrow());
        let allowed = asking.as_deref().is_some_and(|origin| {
            crate::site_answers::answer(&self.profile, origin, crate::site_answers::POPUPS)
                == Some(true)
        });
        if !allowed && popup_blocked(wanted, flag(|out| unsafe { args.IsUserInitiated(out) })) {
            let id = uuid::Uuid::new_v4().to_string();
            let origin = asking.unwrap_or_default();
            if let Some(tab) = self.tab.borrow().clone() {
                BLOCKED.with_borrow_mut(|asks| asks.insert(id.clone(), (tab, url.clone())));
            }
            self.emit(WebKitEvent::Page(PageEvent::PopupBlocked {
                id,
                url,
                origin,
            }));
            return Ok(());
        }
        if wanted == Disposition::Background {
            self.emit(WebKitEvent::OpenUrl {
                url,
                background: true,
            });
            return Ok(());
        }
        let Some(popup) = Page::new(
            self.profile.clone(),
            self.private,
            self.zoom.get(),
            self.muted.get(),
        ) else {
            return Ok(());
        };
        popup.backdrop.set(self.backdrop.get());
        let held = uuid::Uuid::new_v4().to_string();
        HELD.with_borrow_mut(|pages| pages.insert(held.clone(), popup.clone()));
        let later = unsafe { args.GetDeferral() }?;
        let args = args.clone();
        let opener = Rc::downgrade(self);
        popup.when_live(move |live| {
            if let Some(live) = live {
                let _ = unsafe { args.SetNewWindow(&live.web) };
            }
            let _ = unsafe { later.Complete() };
            match opener.upgrade().filter(|opener| !opener.closed.get()) {
                Some(opener) => opener.emit(WebKitEvent::OpenPopup {
                    held,
                    url,
                    background: false,
                    click: None,
                }),
                None => super::drop_held(&held),
            }
        });
        Ok(())
    }

    pub(super) fn when_live(self: &Rc<Self>, then: impl FnOnce(Option<Live>) + 'static) {
        let page = Rc::downgrade(self);
        self.starting.set(true);
        super::runtime::controller(self.host, &self.profile, self.private, move |live| {
            let Some(page) = page.upgrade().filter(|page| !page.closed.get()) else {
                if let Some(live) = live {
                    super::jobs::after(0, move || {
                        let _ = unsafe { live.controller.Close() };
                    });
                }
                return then(None);
            };
            page.starting.set(false);
            let Some(live) = live else {
                return then(None);
            };
            page.when_prepared.borrow_mut().push(Box::new({
                let live = live.clone();
                move || then(Some(live))
            }));
            page.went_live(live);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_the_page_left_alone_keeps_its_modifiers() {
        let key = unclaimed_key(&serde_json::json!({
            "code": 76, "key": "l", "ctrl": true, "alt": false, "shift": true, "repeat": false,
        }))
        .expect("a key");
        assert_eq!(key.key_code, 76);
        assert_eq!(key.characters, "l");
        assert_eq!(key.modifiers, Modifiers::CONTROL.union(Modifiers::SHIFT));
        assert!(!key.is_repeat);
    }

    #[test]
    fn a_page_cannot_send_a_key_that_is_not_one() {
        for bad in [
            serde_json::json!({}),
            serde_json::json!({ "code": 76 }),
            serde_json::json!({ "code": 70000, "key": "" }),
            serde_json::json!({ "code": "76", "key": "l" }),
        ] {
            assert!(unclaimed_key(&bad).is_none(), "{bad}");
        }
    }
}
