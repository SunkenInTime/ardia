use std::sync::{Arc, Weak};
use std::time::Duration;

use ardia_state::{TabId, WindowId};
use ardia_ui::UiHost as _;
use gpui::{AnyWindowHandle, AppContext as _, AsyncApp, Task};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_DOWN, VK_LEFT, VK_LWIN, VK_RIGHT, VK_RWIN, VK_UP, VK_Z,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, HHOOK, IsWindow, IsWindowVisible, KBDLLHOOKSTRUCT,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use super::{
    KEYBOARD, PAGE_KEYS, Taken, docked_devtools_focused, give_back_if_untouched, hosted_page_owner,
    watched_by,
};

const SNAP_KEYS: [u16; 5] = [VK_LEFT, VK_UP, VK_RIGHT, VK_DOWN, VK_Z];
pub(super) const WINDOWS_KEYS: [u16; 2] = [VK_LWIN, VK_RWIN];
pub(super) const SNAP_SETTLES: Duration = Duration::from_millis(150);
pub(super) const SNAP_LIMIT: Duration = Duration::from_secs(5);

pub(super) struct Shown {
    app: Weak<crate::AppCoordinator>,
    window: WindowId,
    page: TabId,
    held_by_its_window: bool,
}

pub(super) struct Snap {
    armed_by: isize,
    owed: Option<(Taken, isize)>,
    _timer: Option<Task<()>>,
    pub(super) hook: HHOOK,
}

impl Snap {
    pub(super) const IDLE: Self = Self {
        armed_by: 0,
        owed: None,
        _timer: None,
        hook: std::ptr::null_mut(),
    };

    pub(super) fn drop_closed(&mut self, owners: &[isize]) {
        self.owed
            .take_if(|(taken, _)| !owners.contains(&taken.owner));
        if !owners.contains(&self.armed_by) {
            self.unhook();
        }
    }

    fn unhook(&mut self) {
        unsafe { UnhookWindowsHookEx(self.hook) };
        self.hook = std::ptr::null_mut();
    }

    fn windows_key_came_up(&mut self) {
        self.unhook();
        if let Some((taken, _)) = &self.owed {
            self._timer = Some(end_snap_after(&taken.cx, SNAP_SETTLES));
        }
    }
}

pub(super) fn watch_for_snap_key(target: HWND) -> Option<()> {
    let page_owner = hosted_page_owner(target);
    PAGE_KEYS.with_borrow_mut(|keys| {
        let owed = keys.snap.owed.as_ref().map(|(taken, _)| taken.owner);
        let owner = page_owner.or(owed.filter(|owner| *owner == target as isize))?;
        let (_, cx) = keys.watching(owner)?;
        keys.snap.unhook();
        keys.snap.armed_by = owner;
        keys.snap._timer = Some(end_snap_after(&cx, SNAP_LIMIT));
        keys.snap.hook = unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(snap_hook), module, 0)
        };
        Some(())
    })
}

fn take_for_snap_key() -> Option<()> {
    let keyboard = KEYBOARD.get();
    let page = (keyboard.holder)();
    let owner = hosted_page_owner(page)?;
    let (window, mut cx) = watched_by(owner)?;
    let focused = cx.update_window(window, |_, window, cx| window.focused(cx));
    let taken = Taken {
        owner,
        window,
        cx,
        focused: focused.ok()?,
        by_plugin: false,
        shown: shown_in(window, page),
        asked: None,
    };
    keyboard.moves_to(owner as HWND).then_some(())?;
    PAGE_KEYS.with_borrow_mut(|keys| keys.snap.owed = Some((taken, page as isize)));
    Some(())
}

fn end_snap_after(cx: &AsyncApp, time: Duration) -> Task<()> {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(time).await;
        let owed = PAGE_KEYS.with_borrow_mut(|keys| {
            keys.snap.unhook();
            keys.snap.owed.take()
        });
        if let Some((taken, page)) = owed {
            give_back_if_untouched(taken, page);
        }
    })
}

fn a_windows_key_is_down_besides(key: u16) -> bool {
    let down = KEYBOARD.get().down;
    WINDOWS_KEYS
        .into_iter()
        .any(|windows| windows != key && down(windows))
}

pub(super) fn windows_key_let_go(key: u16) {
    if WINDOWS_KEYS.contains(&key) && !a_windows_key_is_down_besides(key) {
        PAGE_KEYS.with_borrow_mut(|keys| keys.snap.windows_key_came_up());
    }
}

pub(super) unsafe extern "system" fn snap_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let mut held = true;
    if code == HC_ACTION as i32 {
        let key = unsafe { (*(lparam as *const KBDLLHOOKSTRUCT)).vkCode } as u16;
        let down = [WM_KEYDOWN, WM_SYSKEYDOWN].contains(&(wparam as u32));
        held = (down && WINDOWS_KEYS.contains(&key)) || a_windows_key_is_down_besides(key);
        if held && down && SNAP_KEYS.contains(&key) {
            take_for_snap_key();
        }
    }
    let passed = unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
    if !held {
        PAGE_KEYS.with_borrow_mut(|keys| keys.snap.windows_key_came_up());
    }
    passed
}

fn shown_in(window: AnyWindowHandle, keyboard: HWND) -> Option<Shown> {
    crate::menu_tracking::coordinators()
        .into_iter()
        .find_map(|app| {
            let state = app.shown_state();
            let mut windows = state.windows.keys();
            let id = windows.find(|id| app.gpui_window(id) == Some(window))?;
            let page = state.shown_page(id.as_str())?.id.clone();
            let only_page =
                state.shown_peek(id.as_str()).is_none() && state.split_of(page.as_str()).is_none();
            Some(Shown {
                app: Arc::downgrade(&app),
                window: id.clone(),
                page,
                held_by_its_window: only_page || docked_devtools_focused(keyboard),
            })
        })
}

pub(super) fn give_back(page: HWND, before: Option<Shown>, asked: Option<TabId>) -> Option<()> {
    let page_shown = unsafe { IsWindow(page) != 0 && IsWindowVisible(page) != 0 };
    let Some(before) = before else {
        return page_shown.then(|| (KEYBOARD.get().give)(page));
    };
    let app = before.app.upgrade()?;
    let shown = app
        .store()
        .snapshot()
        .shown_page(before.window.as_str())?
        .id
        .clone();
    match next_page(
        &before.page,
        before.held_by_its_window,
        page_shown,
        &shown,
        asked.as_ref(),
    ) {
        NextPage::TheSameWindow => (KEYBOARD.get().give)(page),
        NextPage::TheOneAskedFor => {
            app.focus_page(shown);
        }
        NextPage::None => {}
    }
    Some(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NextPage {
    TheSameWindow,
    TheOneAskedFor,
    None,
}

pub(super) fn next_page(
    before: &TabId,
    held_by_its_window: bool,
    its_window_shows: bool,
    shown: &TabId,
    asked: Option<&TabId>,
) -> NextPage {
    let asked = asked == Some(shown);
    if its_window_shows && shown == before && (held_by_its_window || !asked) {
        NextPage::TheSameWindow
    } else if asked {
        NextPage::TheOneAskedFor
    } else {
        NextPage::None
    }
}

pub(crate) fn page_may_focus(app: &crate::AppCoordinator, tab: &TabId) -> Option<()> {
    let state = app.store().snapshot();
    let shown = state.tab(tab.as_str());
    let window = shown.and_then(|tab| app.gpui_window(&tab.window_id));
    PAGE_KEYS.with_borrow_mut(|keys| {
        let owed = keys.snap.owed.as_mut();
        let owed = owed.filter(|(taken, _)| Some(taken.window) == window);
        let asked = owed.map(|(taken, _)| taken.asked = Some(tab.clone()));
        asked.is_none().then_some(())
    })
}
