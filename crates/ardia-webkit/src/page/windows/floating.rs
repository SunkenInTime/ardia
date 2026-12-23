use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_WINDOW_CORNER_PREFERENCE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, WS_CAPTION, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{BOOL, HSTRING};

use super::{Live, Page, text};

const ANSWERED_WITHIN: Duration = Duration::from_secs(2);
const LEAVES_WITHIN_MS: u32 = 800;
const DEFAULT_SIZE: (u32, u32) = (360, 240);
const SMALLEST: (i32, i32) = (240, 80);
const MARGIN: i32 = 16;

#[derive(Clone, Copy)]
pub(super) struct Asked {
    at: Instant,
    size: (u32, u32),
}

impl From<&serde_json::Value> for Asked {
    fn from(data: &serde_json::Value) -> Self {
        let side = |name: &str| {
            data.get(name)
                .and_then(serde_json::Value::as_f64)
                .map_or(0, |side| side as u32)
        };
        Self {
            at: Instant::now(),
            size: (side("width"), side("height")),
        }
    }
}

struct Floating {
    page: Rc<Page>,
    opener: Weak<Page>,
}

thread_local! {
    static OPEN: RefCell<Option<Floating>> = const { RefCell::new(None) };
}

fn hidden_instance() -> bool {
    std::env::var_os("ARDIA_BACKGROUND").is_some_and(|on| !on.is_empty() && on != "0")
}

pub(super) fn is(page: &Page) -> bool {
    OPEN.with_borrow(|open| {
        open.as_ref()
            .is_some_and(|open| open.page.host == page.host)
    })
}

fn wanted_size(asked: (u32, u32), work: (i32, i32), dpi: u32) -> (i32, i32) {
    let side = |asked: u32, fallback: u32, least: i32, room: i32| {
        let asked = if asked == 0 { fallback } else { asked };
        let scale = |value: i64| (value * i64::from(dpi) / 96) as i32;
        let most = (room * 4 / 5).max(scale(i64::from(least)));
        scale(i64::from(asked.min(10_000))).clamp(scale(i64::from(least)), most)
    };
    (
        side(asked.0, DEFAULT_SIZE.0, SMALLEST.0, work.0),
        side(asked.1, DEFAULT_SIZE.1, SMALLEST.1, work.1),
    )
}

fn work_area(near: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromWindow(near, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcWork
}

fn show(page: &Page, near: HWND, title: &str, dark: bool, asked: (u32, u32)) {
    let host = page.host;
    let style =
        WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
    let extra = WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
    let dpi = unsafe { GetDpiForWindow(near) }.max(96);
    let work = work_area(near);
    let (width, height) = wanted_size(asked, (work.right - work.left, work.bottom - work.top), dpi);
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    let round: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    let dark = BOOL::from(dark);
    let margin = MARGIN * dpi as i32 / 96;
    unsafe {
        let _ = SetWindowTextW(host, &HSTRING::from(title));
        SetWindowLongPtrW(host, GWL_STYLE, style.0 as isize);
        SetWindowLongPtrW(host, GWL_EXSTYLE, extra.0 as isize);
        let _ = DwmSetWindowAttribute(
            host,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
        let _ = DwmSetWindowAttribute(
            host,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of_val(&dark) as u32,
        );
        let _ = AdjustWindowRectExForDpi(&mut frame, style, false, extra, dpi);
        let (across, down) = (frame.right - frame.left, frame.bottom - frame.top);
        let _ = SetWindowPos(
            host,
            Some(HWND_TOPMOST),
            work.right - across - margin,
            work.bottom - down - margin,
            across,
            down,
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
    }
    page.fit();
    if let Some(live) = page.live() {
        let _ = unsafe { live.controller.SetIsVisible(true) };
    }
}

pub(super) fn close(page: &Page) {
    let open = OPEN.with_borrow_mut(|open| {
        if open
            .as_ref()
            .is_some_and(|open| open.page.host == page.host)
        {
            open.take()
        } else {
            None
        }
    });
    if let Some(open) = open {
        open.page.close();
    }
}

pub(super) fn leave(page: &Rc<Page>) {
    let opener = OPEN
        .with_borrow(|open| open.as_ref().and_then(|open| open.opener.upgrade()))
        .and_then(|opener| opener.live());
    let Some(Live { web, .. }) = opener else {
        return close(page);
    };
    super::bridge::evaluate_main(
        &web,
        "documentPictureInPicture.window?.close()".into(),
        |_| {},
    );
    let page = Rc::downgrade(page);
    super::jobs::after(LEAVES_WITHIN_MS, move || {
        if let Some(page) = page.upgrade() {
            close(&page);
        }
    });
}

pub(super) fn opener_closed(host: HWND) {
    let page = OPEN.with_borrow(|open| {
        open.as_ref()
            .filter(|open| {
                open.opener
                    .upgrade()
                    .is_none_or(|opener| opener.host == host)
            })
            .map(|open| open.page.clone())
    });
    if let Some(page) = page {
        close(&page);
    }
}

impl Page {
    pub(super) fn floats(&self, url: &str) -> Option<(u32, u32)> {
        self.floating_asked
            .take()
            .filter(|asked| url == "about:blank" && asked.at.elapsed() < ANSWERED_WITHIN)
            .map(|asked| asked.size)
    }

    pub(super) fn open_floating(
        self: &Rc<Self>,
        args: &ICoreWebView2NewWindowRequestedEventArgs,
        asked: (u32, u32),
    ) -> windows::core::Result<()> {
        let Some(page) = Page::new(self.profile.clone(), self.private, 1.0, self.muted.get())
        else {
            return Ok(());
        };
        let before = OPEN.with_borrow_mut(|open| {
            open.replace(Floating {
                page: page.clone(),
                opener: Rc::downgrade(self),
            })
        });
        if let Some(before) = before {
            before.page.close();
        }
        let title = self
            .live()
            .map(|live| text(|out| unsafe { live.web.DocumentTitle(out) }))
            .unwrap_or_default();
        let dark = self
            .backdrop
            .get()
            .is_some_and(|color| color.r + color.g + color.b < 1.5);
        let near = HWND(self.owner.get() as *mut _);
        let later = unsafe { args.GetDeferral() }?;
        let args = args.clone();
        let shown = Rc::downgrade(&page);
        page.when_live(move |live| {
            if let Some(live) = &live {
                let _ = unsafe { args.SetNewWindow(&live.web) };
            }
            let _ = unsafe { later.Complete() };
            let Some(page) = shown.upgrade() else {
                return;
            };
            if live.is_none() {
                return close(&page);
            }
            if hidden_instance() {
                log::info!("a floating page stays off screen in a background instance");
                return;
            }
            show(&page, near, &title, dark, asked);
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::wanted_size;

    #[test]
    fn a_floating_page_keeps_its_asked_size_within_the_screen() {
        let work = (1920, 1040);
        assert_eq!(wanted_size((300, 200), work, 96), (300, 200));
        assert_eq!(wanted_size((300, 200), work, 192), (600, 400));
        assert_eq!(wanted_size((0, 0), work, 96), (360, 240));
        assert_eq!(wanted_size((1, 1), work, 96), (240, 80));
        assert_eq!(wanted_size((9000, u32::MAX), work, 96), (1536, 832));
        assert_eq!(wanted_size((300, 200), (0, 0), 96), (240, 80));
    }
}
