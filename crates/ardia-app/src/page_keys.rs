use std::cell::{Cell, RefCell};

use ardia_state::{TabId, WindowId};
use gpui::{AnyWindowHandle, AppContext as _, AsyncApp};
use ardia_state::{TabId, WindowId};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetFocus, GetKeyState, GetKeyboardLayout, GetKeyboardState, HKL,
    IsWindowEnabled, SetFocus, ToUnicodeEx, VK_CAPITAL, VK_CONTROL, VK_ESCAPE, VK_F4, VK_LCONTROL,
    VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EnableMenuItem, EnumChildWindows, GA_ROOT, GW_OWNER, GWL_STYLE, GetAncestor,
    GetClassNameW, GetSystemMenu, GetWindow, GetWindowLongW, GetWindowRect, HC_ACTION, HHOOK,
    IsWindow, IsWindowVisible, MF_ENABLED, MF_GRAYED, MSG, PM_REMOVE, PostMessageW,
    RegisterWindowMessageW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE,
    SendMessageW, SetWindowsHookExW, TPM_RETURNCMD, TrackPopupMenu, UnhookWindowsHookEx,
    WH_GETMESSAGE, WM_CHAR, WM_DEADCHAR, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONUP,
    WM_NCDESTROY, WM_NULL, WM_SYSCHAR, WM_SYSCOMMAND, WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WS_CAPTION, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};
use windows_sys::core::BOOL;

mod snap;

pub(crate) use snap::page_may_focus;
use snap::{Shown, Snap, WINDOWS_KEYS, give_back, watch_for_snap_key, windows_key_let_go};

const PAGE_CLASS: &str = "Chrome_RenderWidgetHostHWND";
const PAGE_WINDOW_CLASS_PREFIX: &str = "Chrome_WidgetWin_";
const EDGE_PAGE_CLASS: &str = ardia_webkit::page::PAGE_WINDOW_CLASS;
const OFF_THE_PAGE: LPARAM = 0xFFFF_FFFF;
const KEYBOARD_LOSS_SUBCLASS: usize = 0x41D1;
const MODIFIERS: [u16; 5] = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
static DEVTOOLS_FOCUS: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| unsafe {
    RegisterWindowMessageW(windows_sys::w!("Ardia.DockedDevToolsFocused"))
});

struct Watched {
    owner: isize,
    window: AnyWindowHandle,
    cx: AsyncApp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Claim {
    owner: isize,
    page: isize,
    key: usize,
    scan: isize,
    route: Route,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldModifier {
    owner: isize,
    key: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Leave,
    Redirect(isize),
    CopyTo(isize),
    Drop,
}

struct PageKeys {
    watched: Vec<Watched>,
    claims: Vec<Claim>,
    modifiers: Vec<HeldModifier>,
    snap: Snap,
    hook: HHOOK,
}

impl PageKeys {
    fn drop_closed(&mut self) {
        self.watched
            .retain(|watched| unsafe { IsWindow(watched.owner as HWND) } != 0);
        let owners: Vec<isize> = self.watched.iter().map(|watched| watched.owner).collect();
        self.claims.retain(|claim| owners.contains(&claim.owner));
        self.modifiers.retain(|held| owners.contains(&held.owner));
        self.snap.drop_closed(&owners);
    }

    fn watching(&self, owner: isize) -> Option<(AnyWindowHandle, AsyncApp)> {
        self.watched
            .iter()
            .find(|watched| watched.owner == owner)
            .map(|watched| (watched.window, watched.cx.clone()))
    }

    fn sync_hook(&mut self) {
        if self.watched.is_empty() {
            if !self.hook.is_null() {
                unsafe { UnhookWindowsHookEx(self.hook) };
                self.hook = std::ptr::null_mut();
            }
            return;
        }
        if self.hook.is_null() {
            self.hook = unsafe {
                SetWindowsHookExW(
                    WH_GETMESSAGE,
                    Some(message_hook),
                    std::ptr::null_mut(),
                    GetCurrentThreadId(),
                )
            };
            if self.hook.is_null() {
                log::warn!(
                    "browser shortcuts stay with a focused page: the key hook didn't install"
                );
            }
        }
    }

    fn claim(
        &mut self,
        owner: isize,
        page: isize,
        key: usize,
        scan: isize,
        route: Route,
        held: impl Fn(u16) -> bool,
    ) {
        self.claims.retain(|claim| claim.key != key);
        self.claims.push(Claim {
            owner,
            page,
            key,
            scan,
            route,
        });
        for modifier in MODIFIERS.into_iter().filter(|modifier| held(*modifier)) {
            let held = HeldModifier {
                owner,
                key: usize::from(modifier),
            };
            if !self.modifiers.contains(&held) {
                self.modifiers.push(held);
            }
        }
    }

    fn pressed_again(&mut self, key: usize, repeat: bool) -> Option<Route> {
        let at = self.claims.iter().position(|claim| claim.key == key)?;
        if !repeat {
            self.claims.remove(at);
            return None;
        }
        Some(self.claims[at].route)
    }

    fn release(&mut self, target: isize, key: usize) -> Route {
        if let Some(at) = self.claims.iter().position(|claim| claim.key == key) {
            return self.claims.remove(at).route;
        }
        if let Some(at) = self.modifiers.iter().position(|held| held.key == key) {
            let held = self.modifiers.remove(at);
            return if target == held.owner {
                Route::Leave
            } else {
                Route::CopyTo(held.owner)
            };
        }
        Route::Leave
    }

    fn typed_by_claimed_key(&self, target: isize, scan: isize) -> Route {
        self.claims
            .iter()
            .find(|claim| claim.page == target && claim.scan == scan)
            .map_or(Route::Leave, |claim| claim.route)
    }
}

thread_local! {
    static PAGE_KEYS: RefCell<PageKeys> = const {
        RefCell::new(PageKeys {
            watched: Vec::new(),
            claims: Vec::new(),
            modifiers: Vec::new(),
            snap: Snap::IDLE,
            hook: std::ptr::null_mut(),
        })
    };
    static KEYBOARD: Cell<Keyboard> = const { Cell::new(Keyboard::SYSTEM) };
    static WINDOW_MENU_OPEN: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy)]
struct Keyboard {
    give: fn(HWND),
    holder: fn() -> HWND,
    window_menu: fn(HWND),
    down: fn(u16) -> bool,
}

impl Keyboard {
    const SYSTEM: Self = Self {
        give: |window| unsafe {
            SetFocus(window);
        },
        holder: || unsafe { GetFocus() },
        window_menu: track_window_menu,
        down: |key| unsafe { GetAsyncKeyState(i32::from(key)) < 0 },
    };

    fn moves_to(self, window: HWND) -> bool {
        (self.give)(window);
        (self.holder)() == window
    }
}

struct Taken {
    owner: isize,
    window: AnyWindowHandle,
    cx: AsyncApp,
    focused: Option<gpui::FocusHandle>,
    by_plugin: bool,
    shown: Option<Shown>,
    asked: Option<TabId>,
}

fn give_back_if_untouched(taken: Taken, page: isize) {
    let Taken {
        owner,
        window,
        cx,
        focused,
        shown,
        asked,
        ..
    } = taken;
    cx.spawn(async move |cx| {
        let keyboard = KEYBOARD.get();
        let unchanged = cx
            .update_window(window, |_, window, cx| {
                window.focused(cx) == focused
                    && !ardia_ui::sidebar::tab_switcher::holds_keys_in(
                        window.window_handle().window_id(),
                    )
            })
            .unwrap_or(false);
        if unchanged && (keyboard.holder)() == owner as HWND {
            give_back(page as HWND, shown, asked);
        }
    })
    .detach();
}

pub fn watch(owner: isize, window: AnyWindowHandle, cx: AsyncApp) {
    if owner == 0 {
        return;
    }
    PAGE_KEYS.with_borrow_mut(|keys| {
        keys.watched
            .retain(|watched| watched.owner != owner && watched.window != window);
        keys.drop_closed();
        keys.watched.push(Watched { owner, window, cx });
        keys.sync_hook();
    });
    ardia_ui::keybindings::page_keyboard::set_page_keyboard_owner(focused_page_window);
    ardia_ui::keybindings::page_keyboard::set_page_keyboard_taker(take_keyboard_from_page);
}

fn watched_by(owner: isize) -> Option<(AnyWindowHandle, AsyncApp)> {
    PAGE_KEYS.with_borrow(|keys| keys.watching(owner))
}

fn focused_page_window() -> Option<gpui::WindowId> {
    let owner = hosted_page_owner((KEYBOARD.get().holder)())?;
    watched_by(owner).map(|(window, _)| window.window_id())
}

pub fn forget(window: AnyWindowHandle) {
    PAGE_KEYS.with_borrow_mut(|keys| {
        keys.watched.retain(|watched| watched.window != window);
        keys.drop_closed();
        keys.sync_hook();
    });
}

pub fn watches(window: AnyWindowHandle) -> bool {
    PAGE_KEYS.with_borrow(|keys| keys.watched.iter().any(|watched| watched.window == window))
}

fn owner_of_page_with_keyboard(window: AnyWindowHandle) -> Option<isize> {
    let owner = hosted_page_owner((KEYBOARD.get().holder)())?;
    PAGE_KEYS
        .with_borrow(|keys| {
            keys.watched
                .iter()
                .any(|watched| watched.window == window && watched.owner == owner)
        })
        .then_some(owner)
}

pub(crate) fn page_has_keyboard_in(window: AnyWindowHandle) -> bool {
    owner_of_page_with_keyboard(window).is_some()
}

fn take_keyboard_from_page(window: AnyWindowHandle) {
    if let Some(owner) = owner_of_page_with_keyboard(window) {
        (KEYBOARD.get().give)(owner as HWND);
    }
}

fn class_of(window: HWND) -> String {
    let mut name = [0u16; 64];
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)])
}

fn scan_of(lparam: LPARAM) -> isize {
    (lparam >> 16) & 0x1FF
}

fn hosted_page_owner(target: HWND) -> Option<isize> {
    if target.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(target, GA_ROOT) };
    let class = class_of(target);
    if !root.is_null() && class_of(root) == EDGE_PAGE_CLASS {
        return enabled_owner(root);
    }
    let page_view = class == PAGE_CLASS;
    let page_window = root == target && class.starts_with(PAGE_WINDOW_CLASS_PREFIX);
    if !page_view && !page_window {
        return None;
    }
    if root.is_null() || !class_of(root).starts_with(PAGE_WINDOW_CLASS_PREFIX) {
        return None;
    }
    enabled_owner(root)
}

fn enabled_owner(page: HWND) -> Option<isize> {
    let owner = unsafe { GetWindow(page, GW_OWNER) };
    if owner.is_null() || unsafe { IsWindowEnabled(owner) } == 0 {
        return None;
    }
    Some(owner as isize)
}

pub(crate) fn key_pressed_in_edge(page: isize, message: u32, key: usize, detail: isize) -> bool {
    match route(message, page as HWND, key, detail) {
        Route::Leave => false,
        Route::Drop => true,
        Route::Redirect(owner) | Route::CopyTo(owner) => unsafe {
            PostMessageW(owner as HWND, message, key, detail) != 0
        },
    }
}

fn extension_view_owner(target: HWND) -> Option<isize> {
    let class = class_of(target);
    if class != PAGE_CLASS && !class.starts_with(PAGE_WINDOW_CLASS_PREFIX) {
        return None;
    }
    let root = unsafe { GetAncestor(target, GA_ROOT) };
    (root != target && unsafe { IsWindowEnabled(root) } != 0).then_some(root as isize)
}

unsafe extern "system" fn count_page_view(window: HWND, views: LPARAM) -> BOOL {
    if class_of(window) == PAGE_CLASS && unsafe { IsWindowVisible(window) } != 0 {
        unsafe { *(views as *mut usize) += 1 };
    }
    1
}

pub(crate) fn shares_its_window(page: HWND) -> bool {
    let mut views = 0usize;
    unsafe {
        let root = GetAncestor(page, GA_ROOT);
        EnumChildWindows(root, Some(count_page_view), &raw mut views as LPARAM);
    }
    views > 1
}

fn header_spot(
    app: &crate::coordinator::AppCoordinator,
    event: &MSG,
) -> Option<crate::page_window_drag::Spot> {
    let owner = hosted_page_owner(event.hwnd)?;
    let modified = MODIFIERS
        .iter()
        .any(|&key| unsafe { GetKeyState(i32::from(key)) < 0 });
    if modified || crate::page_inert::is_inert(owner) {
        return None;
    }
    let (window, mut cx) = watched_by(owner)?;
    let mut point = POINT {
        x: i32::from(event.lParam as i16),
        y: i32::from((event.lParam >> 16) as i16),
    };
    unsafe { MapWindowPoints(event.hwnd, owner as HWND, &mut point, 1) };
    let (tab, any_site, scale) = window
        .downcast::<ardia_ui::BrowserWindowView>()?
        .update(&mut cx, |view, window, _| {
            let scale = window.scale_factor();
            let position = gpui::point(
                gpui::px(point.x as f32 / scale),
                gpui::px(point.y as f32 / scale),
            );
            let tab = view.hosted_page_at(position, window)?;
            let state = view.state();
            let listed = state.tab(tab.as_str())?;
            let id = view.window_id().as_str();
            let web = listed.url.starts_with("https://") || listed.url.starts_with("http://");
            let any_site = state.settings.drag_window_from_any_site;
            let admitted = web
                && !window.is_fullscreen()
                && state.window(id)?.active_tab() == Some(&tab)
                && (any_site || state.page_frame_inset_in(id, false) == 0.0);
            admitted.then(|| (tab, any_site, f64::from(scale)))
        })
        .ok()??;
    if app.devtools_open(&tab) && shares_its_window(event.hwnd) {
        return None;
    }
    Some(crate::page_window_drag::Spot {
        owner,
        scale,
        tab: app.engine_tab(&tab)?,
        any_site,
    })
}

fn move_window(page: HWND, owner: isize) {
    let Some((window, mut cx)) = watched_by(owner) else {
        return;
    };
    unsafe { SendMessageW(page, WM_LBUTTONUP, 0, OFF_THE_PAGE) };
    let started = cx.update_window(window, |_, window, _| {
        ardia_ui::sidebar::header::move_window_natively(window);
    });
    if started.is_ok() {
        log::debug!("a drag from the top of a page moves its window");
    }
}

pub(crate) fn page_under(event: &MSG) -> Option<(WindowId, Option<TabId>, f64)> {
    let owner = hosted_page_owner(event.hwnd)?;
    if crate::page_inert::is_inert(owner) {
        return None;
    }
    let (handle, mut cx) = watched_by(owner)?;
    if let Some(little) = handle.downcast::<ardia_ui::little_ardia::LittleArdiaWindowView>() {
        return little
            .update(&mut cx, |view, window, _| {
                (
                    view.window_id().clone(),
                    None,
                    f64::from(window.scale_factor()),
                )
            })
            .ok();
    }
    let mut at = POINT {
        x: i32::from(event.lParam as i16),
        y: i32::from((event.lParam >> 16) as i16),
    };
    unsafe { MapWindowPoints(event.hwnd, owner as HWND, &mut at, 1) };
    handle
        .downcast::<ardia_ui::BrowserWindowView>()?
        .update(&mut cx, |view, window, _| {
            let scale = window.scale_factor();
            let [x, y] = [at.x, at.y].map(|at| gpui::px(at as f32 / scale));
            let tab = view.hosted_page_at(gpui::point(x, y), window)?;
            Some((view.window_id().clone(), Some(tab), f64::from(scale)))
        })
        .ok()?
}

fn docked_devtools_focused(target: HWND) -> bool {
    let root = unsafe { GetAncestor(target, GA_ROOT) };
    *DEVTOOLS_FOCUS != 0 && unsafe { SendMessageW(root, *DEVTOOLS_FOCUS, 0, 0) != 0 }
}

fn alt_gr_types_text_on(layout: HKL, state: &[u8; 256], key: u32, scan: u32) -> bool {
    let down = |key: u16| state[usize::from(key)] & 0x80 != 0;
    if !down(VK_RMENU) || !down(VK_LCONTROL) {
        return false;
    }
    let mut typed = [0u16; 8];
    let count = unsafe {
        ToUnicodeEx(
            key,
            scan,
            state.as_ptr(),
            typed.as_mut_ptr(),
            typed.len() as i32,
            0x4,
            layout,
        )
    };
    let Ok(count) = usize::try_from(count) else {
        return true;
    };
    String::from_utf16_lossy(&typed[..count.min(typed.len())])
        .chars()
        .next()
        .is_some_and(|first| !first.is_control())
}

fn alt_gr_types_text(wparam: WPARAM, lparam: LPARAM) -> bool {
    let mut state = [0u8; 256];
    if unsafe { GetKeyboardState(state.as_mut_ptr()) } == 0 {
        return false;
    }
    let scan = ((lparam >> 16) & 0xFF) as u32;
    let layout = unsafe { GetKeyboardLayout(0) };
    alt_gr_types_text_on(layout, &state, (wparam & 0xFFFF) as u32, scan)
}

unsafe extern "system" fn keyboard_loss_proc(
    page: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if message == WM_KILLFOCUS || message == WM_NCDESTROY {
        unsafe { RemoveWindowSubclass(page, Some(keyboard_loss_proc), id) };
        let receiver = wparam as HWND;
        let still_watched = message == WM_KILLFOCUS
            && in_same_page(page, receiver)
            && watch_keyboard_loss(receiver);
        if !still_watched {
            ardia_ui::keybindings::page_keyboard::page_lost_keyboard();
        }
    }
    unsafe { DefSubclassProc(page, message, wparam, lparam) }
}

fn in_same_page(page: HWND, receiver: HWND) -> bool {
    !receiver.is_null() && unsafe { GetAncestor(receiver, GA_ROOT) == GetAncestor(page, GA_ROOT) }
}

fn watch_keyboard_loss(page: HWND) -> bool {
    let watching = unsafe {
        SetWindowSubclass(page, Some(keyboard_loss_proc), KEYBOARD_LOSS_SUBCLASS, 0) != 0
    };
    if !watching {
        log::warn!("a plugin chord ends early: its page's focus can't be watched");
    }
    watching
}

fn taken_for(
    message: u32,
    target: HWND,
    wparam: WPARAM,
    lparam: LPARAM,
    escape: bool,
) -> Option<Taken> {
    if message != WM_KEYDOWN && message != WM_SYSKEYDOWN {
        return None;
    }
    let owner = match hosted_page_owner(target) {
        Some(owner) => owner,
        None if escape => return None,
        None => extension_view_owner(target)?,
    };
    let (window, mut cx) = watched_by(owner)?;
    let dismiss = escape && crate::page_inert::is_inert(owner);
    let keystroke = if dismiss || alt_gr_types_text(wparam, lparam) {
        None
    } else {
        gpui_platform::windows_key_down_keystroke(message, wparam, lparam)
    };
    let key = (wparam & 0xFFFF) as u16;
    if keystroke.is_none() && (key == VK_CAPITAL || MODIFIERS.contains(&key)) {
        return None;
    }
    match cx.update_window(window, |_, window, cx| {
        let plugins_listen = ardia_ui::keybindings::plugins::has_live_bindings(cx);
        if let Some(keystroke) = keystroke {
            let watched = !plugins_listen || watch_keyboard_loss(target);
            let event = gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: lparam & (1 << 30) != 0,
                prefer_character_input: false,
            };
            let by_plugin = window.offer_key_before_native_view(&event, cx);
            if !watched {
                ardia_ui::keybindings::page_keyboard::page_lost_keyboard();
            }
            if by_plugin {
                return Some((window.focused(cx), true));
            }
            use ardia_ui::keybindings::{COPY_URL_COMMAND, DEVTOOLS_CONTEXT, reserved_command_for};
            let mut contexts = window.context_stack();
            let command = reserved_command_for(&keystroke, &contexts, cx)?;
            if command.as_ref() == COPY_URL_COMMAND && docked_devtools_focused(target) {
                contexts.push(gpui::KeyContext::parse(DEVTOOLS_CONTEXT).ok()?);
                reserved_command_for(&keystroke, &contexts, cx)?;
            }
        } else if !dismiss {
            if plugins_listen {
                window.dispatch_event(gpui::PlatformInput::KeySequenceInterrupted, cx);
            }
            return None;
        }
        Some((window.focused(cx), false))
    }) {
        Ok(taken) => taken.map(|(focused, by_plugin)| Taken {
            owner,
            window,
            cx,
            focused,
            by_plugin,
            shown: None,
            asked: None,
        }),
        Err(_) => {
            if unsafe { IsWindow(owner as HWND) } == 0 {
                forget(window);
            }
            None
        }
    }
}

fn post_window_close(message: u32, target: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
    let alt_held = lparam & (1 << 29) != 0;
    let control_held = unsafe { GetKeyState(i32::from(VK_CONTROL)) < 0 };
    let repeat = lparam & (1 << 30) != 0;
    if message != WM_SYSKEYDOWN
        || wparam & 0xFFFF != usize::from(VK_F4)
        || !alt_held
        || control_held
        || repeat
    {
        return None;
    }
    let owner = hosted_page_owner(target)?;
    let watched =
        PAGE_KEYS.with_borrow(|keys| keys.watched.iter().any(|watched| watched.owner == owner));
    let posted = watched
        && unsafe { PostMessageW(owner as HWND, WM_SYSCOMMAND, SC_CLOSE as WPARAM, 0) } != 0;
    posted.then_some(owner)
}

fn forward_page_escape(target: HWND) -> bool {
    let Some(owner) = hosted_page_owner(target) else {
        return false;
    };
    let Some((window, mut cx)) = watched_by(owner) else {
        return false;
    };
    let forwarded = cx
        .update_window(window, |_, window, cx| {
            if !ardia_ui::chrome_slots::window_recoverable(window.window_handle().window_id()) {
                return false;
            }
            window.dispatch_action(
                Box::new(ardia_ui::keybindings::RunReservedCommand {
                    id: ardia_ui::keybindings::PAGE_ESCAPE_COMMAND.into(),
                }),
                cx,
            );
            true
        })
        .unwrap_or(false);
    if forwarded {
        ardia_telemetry::counts::count("windows_page_escapes_forwarded");
    }
    forwarded
}

fn window_menu_items(style: u32) -> [(u32, bool); 5] {
    let has = |bit: u32| style & bit != 0;
    let maximized = has(WS_MAXIMIZE);
    [
        (SC_RESTORE, maximized),
        (SC_MOVE, !maximized),
        (SC_SIZE, has(WS_THICKFRAME) && !maximized),
        (SC_MINIMIZE, has(WS_MINIMIZEBOX)),
        (SC_MAXIMIZE, has(WS_MAXIMIZEBOX) && !maximized),
    ]
}

fn track_window_menu(owner: HWND) {
    let style = unsafe { GetWindowLongW(owner, GWL_STYLE) } as u32;
    let menu = unsafe { GetSystemMenu(owner, 0) };
    if style & WS_SYSMENU == 0 || menu.is_null() {
        return;
    }
    for (command, enabled) in window_menu_items(style) {
        let state = if enabled { MF_ENABLED } else { MF_GRAYED };
        unsafe { EnableMenuItem(menu, command, state) };
    }
    let (mut frame, mut bounds) = (RECT::default(), RECT::default());
    let command = unsafe {
        AdjustWindowRectExForDpi(&mut frame, style | WS_CAPTION, 0, 0, GetDpiForWindow(owner));
        GetWindowRect(owner, &mut bounds);
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD,
            bounds.left - frame.left,
            bounds.top - frame.top,
            0,
            owner,
            std::ptr::null(),
        )
    };
    if command != 0 && unsafe { IsWindow(owner) } != 0 {
        unsafe { PostMessageW(owner, WM_SYSCOMMAND, command as WPARAM, 0) };
    }
}

fn window_menu_key(message: u32, target: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<Route> {
    let alt_held = lparam & (1 << 29) != 0;
    if message != WM_SYSCHAR || wparam != usize::from(VK_SPACE) || !alt_held {
        return None;
    }
    let owner = hosted_page_owner(target)?;
    let cx = PAGE_KEYS.with_borrow(|keys| {
        let watched = keys.watched.iter().find(|watched| watched.owner == owner)?;
        Some(watched.cx.clone())
    })?;
    let repeat = lparam & (1 << 30) != 0;
    if !repeat {
        cx.spawn(async move |_| {
            let keyboard = KEYBOARD.get();
            let page_has_keyboard = hosted_page_owner((keyboard.holder)()) == Some(owner);
            if page_has_keyboard && !WINDOW_MENU_OPEN.replace(true) {
                (keyboard.window_menu)(owner as HWND);
                WINDOW_MENU_OPEN.set(false);
            }
        })
        .detach();
    }
    Some(Route::Drop)
}

fn route(message: u32, target: HWND, wparam: WPARAM, lparam: LPARAM) -> Route {
    match message {
        WM_KEYDOWN | WM_SYSKEYDOWN if WINDOW_MENU_OPEN.get() => Route::Leave,
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let repeat = lparam & (1 << 30) != 0;
            gpui::note_key_repeats(repeat);
            if !repeat && WINDOWS_KEYS.contains(&(wparam as u16)) {
                watch_for_snap_key(target);
                return Route::Leave;
            }
            let again =
                PAGE_KEYS.with_borrow_mut(|keys| keys.pressed_again(wparam & 0xFFFF, repeat));
            if let Some(route) = again {
                return route;
            }
            let escape = message == WM_KEYDOWN
                && crate::popup_host::plain_escape(
                    wparam & 0xFFFF == usize::from(VK_ESCAPE),
                    repeat,
                    || {
                        MODIFIERS
                            .into_iter()
                            .any(|key| unsafe { GetKeyState(i32::from(key)) < 0 })
                    },
                );
            let Some(taken) = taken_for(message, target, wparam, lparam, escape) else {
                if escape {
                    forward_page_escape(target);
                }
                let Some(owner) = post_window_close(message, target, wparam, lparam) else {
                    return Route::Leave;
                };
                PAGE_KEYS.with_borrow_mut(|keys| {
                    keys.claims.push(Claim {
                        owner,
                        page: target as isize,
                        key: wparam & 0xFFFF,
                        scan: scan_of(lparam),
                        route: Route::Drop,
                    })
                });
                return Route::Drop;
            };
            let owner = taken.owner;
            if taken.by_plugin {
                if escape {
                    forward_page_escape(target);
                }
                PAGE_KEYS.with_borrow_mut(|keys| {
                    keys.claim(
                        owner,
                        target as isize,
                        wparam & 0xFFFF,
                        scan_of(lparam),
                        Route::Drop,
                        |_| false,
                    )
                });
                return Route::Drop;
            }
            if !KEYBOARD.get().moves_to(owner as HWND) {
                return Route::Leave;
            }
            give_back_if_untouched(taken, target as isize);
            PAGE_KEYS.with_borrow_mut(|keys| {
                keys.claim(
                    owner,
                    target as isize,
                    wparam & 0xFFFF,
                    scan_of(lparam),
                    Route::Redirect(owner),
                    |key| unsafe { GetKeyState(i32::from(key)) < 0 },
                )
            });
            ardia_telemetry::counts::count("windows_page_shortcuts_taken");
            Route::Redirect(owner)
        }
        WM_KEYUP | WM_SYSKEYUP => {
            gpui::note_key_let_go();
            gpui::note_key_is_up(format!("virtual key {}", wparam & 0xFFFF));
            windows_key_let_go(wparam as u16);
            PAGE_KEYS.with_borrow_mut(|keys| keys.release(target as isize, wparam & 0xFFFF))
        }
        WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR => {
            let claimed = PAGE_KEYS
                .with_borrow(|keys| keys.typed_by_claimed_key(target as isize, scan_of(lparam)));
            if claimed != Route::Leave {
                return claimed;
            }
            window_menu_key(message, target, wparam, lparam).unwrap_or(Route::Leave)
        }
        _ => Route::Leave,
    }
}

unsafe extern "system" fn message_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && wparam == PM_REMOVE as WPARAM && lparam != 0 {
        let queued = lparam as *mut MSG;
        let seen = unsafe { std::ptr::read_unaligned(queued) };
        if let Some(owner) = crate::page_window_drag::window_to_move(&seen, header_spot) {
            unsafe { std::ptr::write_unaligned(&raw mut (*queued).message, WM_NULL) };
            move_window(seen.hwnd, owner);
        }
        match route(seen.message, seen.hwnd, seen.wParam, seen.lParam) {
            Route::Leave => {}
            Route::Redirect(owner) => unsafe {
                std::ptr::write_unaligned(&raw mut (*queued).hwnd, owner as HWND);
            },
            Route::CopyTo(owner) => unsafe {
                PostMessageW(owner as HWND, seen.message, seen.wParam, seen.lParam);
            },
            Route::Drop => unsafe {
                std::ptr::write_unaligned(&raw mut (*queued).message, WM_NULL);
            },
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::snap::{NextPage, SNAP_LIMIT, SNAP_SETTLES, next_page, snap_hook};
    use super::*;
    use gpui::{Context, InteractiveElement, IntoElement, Render, Window};
    use std::time::Duration;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        ActivateKeyboardLayout, EnableWindow, KLF_NOTELLSHELL, LoadKeyboardLayoutW,
        MAPVK_VK_TO_VSC, MapVirtualKeyExW, SetKeyboardState, VK_LEFT, VK_OEM_5, VK_PACKET,
        VK_PROCESSKEY, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_HWNDPARENT, KBDLLHOOKSTRUCT,
        PeekMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SetWindowLongPtrW, ShowWindow,
        WNDCLASSW, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_POPUP,
    };

    struct Browser {
        focus: gpui::FocusHandle,
    }

    impl Render for Browser {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
                .key_context("ArdiaWindow BrowserWindow")
                .track_focus(&self.focus)
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn page_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == *DEVTOOLS_FOCUS {
            return isize::from(DEVTOOLS_FOCUSED.get());
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    fn class(name: &str) -> Vec<u16> {
        let name = wide(name);
        let class = WNDCLASSW {
            lpfnWndProc: Some(page_proc),
            hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
            lpszClassName: name.as_ptr(),
            ..unsafe { std::mem::zeroed() }
        };
        unsafe { RegisterClassW(&class) };
        name
    }

    fn window(class: &[u16], style: u32, parent: HWND) -> HWND {
        unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                style,
                -32000,
                -32000,
                200,
                200,
                parent,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        }
    }

    struct Hosted {
        owner: HWND,
        page_window: HWND,
        page: HWND,
    }

    fn hosted() -> Hosted {
        let owner = window(&wide("STATIC"), WS_OVERLAPPEDWINDOW, std::ptr::null_mut());
        let page_window = window(&class("Chrome_WidgetWin_1"), WS_POPUP, std::ptr::null_mut());
        unsafe { SetWindowLongPtrW(page_window, GWLP_HWNDPARENT, owner as isize) };
        let page = window(&class(PAGE_CLASS), WS_CHILD, page_window);
        Hosted {
            owner,
            page_window,
            page,
        }
    }

    impl Drop for Hosted {
        fn drop(&mut self) {
            for window in [self.page, self.page_window, self.owner] {
                unsafe { DestroyWindow(window) };
            }
        }
    }

    struct Held([u8; 256]);

    impl Held {
        fn keys(keys: &[u16]) -> Self {
            let mut before = [0u8; 256];
            unsafe { GetKeyboardState(before.as_mut_ptr()) };
            let mut held = before;
            for key in keys {
                held[usize::from(*key)] = 0x80;
            }
            unsafe { SetKeyboardState(held.as_ptr()) };
            Self(before)
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            unsafe { SetKeyboardState(self.0.as_ptr()) };
        }
    }

    fn scan_for(key: u16) -> isize {
        match key {
            0x54 => 0x14,
            0x43 => 0x2E,
            0x58 => 0x2D,
            0x09 => 0x0F,
            0x11 => 0x1D,
            VK_F4 => 0x3E,
            _ => 0,
        }
    }

    fn sent(target: HWND, message: u32, key: u16, removed: bool) -> HWND {
        sent_from(target, message, usize::from(key), scan_for(key), removed)
    }

    fn repeated(target: HWND, key: u16) -> HWND {
        sent_from(
            target,
            WM_KEYDOWN,
            usize::from(key),
            scan_for(key) | (1 << 14),
            true,
        )
    }

    fn sent_with_alt(target: HWND, message: u32, key: u16, repeat: bool) -> (HWND, u32) {
        let flags = (1 << 13) | (isize::from(repeat) << 14);
        delivered(
            target,
            message,
            usize::from(key),
            scan_for(key) | flags,
            true,
        )
    }

    fn typed(target: HWND, character: char, key: u16) -> HWND {
        sent_from(target, WM_CHAR, character as usize, scan_for(key), true)
    }

    fn sent_from(target: HWND, message: u32, wparam: usize, scan: isize, removed: bool) -> HWND {
        match delivered(target, message, wparam, scan, removed) {
            (_, WM_NULL) => std::ptr::null_mut(),
            (receiver, _) => receiver,
        }
    }

    fn delivered(
        target: HWND,
        message: u32,
        wparam: usize,
        scan: isize,
        removed: bool,
    ) -> (HWND, u32) {
        let mut queued = MSG {
            hwnd: target,
            message,
            wParam: wparam,
            lParam: (scan << 16) | 1,
            time: 0,
            pt: POINT { x: 0, y: 0 },
        };
        unsafe {
            message_hook(
                HC_ACTION as i32,
                if removed { PM_REMOVE as WPARAM } else { 0 },
                &mut queued as *mut MSG as LPARAM,
            )
        };
        if queued.message == WM_NULL {
            return (std::ptr::null_mut(), WM_NULL);
        }
        (queued.hwnd, queued.message)
    }

    fn copies_queued_for(owner: HWND, message: u32) -> usize {
        queued_for(owner, message).len()
    }

    fn queued_for(window: HWND, message: u32) -> Vec<(WPARAM, LPARAM)> {
        let mut found = Vec::new();
        let mut queued: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut queued, window, message, message, PM_REMOVE) } != 0 {
            found.push((queued.wParam, queued.lParam));
        }
        found
    }

    fn browser(cx: &mut gpui::TestAppContext) -> AnyWindowHandle {
        cx.update(ardia_ui::keybindings::bind_defaults);
        let handle: AnyWindowHandle = cx
            .add_window(|window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                Browser { focus }
            })
            .into();
        cx.run_until_parked();
        handle
    }

    thread_local! {
        static FAKE_FOCUS: Cell<isize> = const { Cell::new(0) };
        static DEVTOOLS_FOCUSED: Cell<bool> = const { Cell::new(false) };
        static FOCUS_STICKS: Cell<bool> = const { Cell::new(true) };
        static WINDOW_MENUS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
        static WINDOWS_KEYS_DOWN: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
    }

    fn keyboard_moves(moves: bool) {
        FOCUS_STICKS.set(moves);
        KEYBOARD.set(Keyboard {
            give: |window| {
                if FOCUS_STICKS.get() {
                    FAKE_FOCUS.set(window as isize);
                }
            },
            holder: || FAKE_FOCUS.get() as HWND,
            window_menu: |owner| WINDOW_MENUS.with_borrow_mut(|menus| menus.push(owner as isize)),
            down: |key| {
                let mut keys = WINDOWS_KEYS.into_iter().zip(WINDOWS_KEYS_DOWN.get());
                keys.any(|(windows, down)| windows == key && down)
            },
        });
    }

    const T: u16 = 0x54;
    const C: u16 = 0x43;
    const X: u16 = 0x58;

    fn plugin_runs(
        shortcuts: &[&str],
        handle: AnyWindowHandle,
        cx: &mut gpui::TestAppContext,
    ) -> (std::rc::Rc<Cell<usize>>, gpui::Subscription) {
        use ardia_ui::keybindings::plugins::{
            PluginBinding, PluginKeymapRegistry, Stroke, cancel_pending, dispatch_live_in,
            set_command_sink,
        };
        let runs = std::rc::Rc::new(Cell::new(0));
        let seen = std::rc::Rc::clone(&runs);
        let keys = cx.update(|cx| {
            set_command_sink(
                Some(std::rc::Rc::new(
                    move |_: &str, _: &str, _: &mut gpui::App| {
                        seen.set(seen.get() + 1);
                        true
                    },
                )),
                cx,
            );
            for keys in shortcuts {
                let binding = PluginBinding::new("plugin:p", "p.go", keys).expect("a shortcut");
                let _ = cx
                    .default_global::<PluginKeymapRegistry>()
                    .register(binding)
                    .expect("a free shortcut");
            }
            handle
                .update(cx, |_, window, cx| {
                    let id = window.window_handle().window_id();
                    let keys = cx.take_keys_before_native_views(move |event, _, cx| {
                        let stroke = Stroke::from_keystroke(&event.keystroke);
                        let now = std::time::Instant::now();
                        !event.is_held && dispatch_live_in(Some(id), stroke, now, false, cx)
                    });
                    let interrupted = window.on_key_sequence_interrupted(move |_, cx| {
                        cancel_pending(Some(id), cx);
                    });
                    gpui::Subscription::join(keys, interrupted)
                })
                .expect("the window is open")
        });
        (runs, keys)
    }

    #[gpui::test]
    fn taking_the_keyboard_for_find_only_moves_it_from_this_windows_page(
        cx: &mut gpui::TestAppContext,
    ) {
        use ardia_ui::keybindings::page_keyboard::take_from_page;
        let handle = browser(cx);
        let ardia = hosted();
        let other = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        for page in [ardia.page, ardia.page_window] {
            FAKE_FOCUS.set(page as isize);
            assert!(page_has_keyboard_in(handle));
            take_from_page(handle);
            assert_eq!(FAKE_FOCUS.get(), ardia.owner as isize);
            assert!(!page_has_keyboard_in(handle));
        }
        FAKE_FOCUS.set(0);
        assert!(
            !page_has_keyboard_in(handle),
            "another app in front leaves this thread without a focused window"
        );
        FAKE_FOCUS.set(other.page as isize);
        assert!(!page_has_keyboard_in(handle));
        take_from_page(handle);
        assert_eq!(FAKE_FOCUS.get(), other.page as isize);
        forget(handle);
    }

    #[gpui::test]
    fn a_plugin_shortcut_pressed_in_a_hosted_page_runs_once_and_never_reaches_the_page(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let (runs, _keys) = plugin_runs(&["ctrl-shift-x"], handle, cx);
        let ardia = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        FAKE_FOCUS.set(ardia.page as isize);

        let _held = Held::keys(&[VK_CONTROL, VK_LCONTROL, VK_SHIFT]);
        let nowhere: HWND = std::ptr::null_mut();
        assert_eq!(sent(ardia.page, WM_KEYDOWN, C, true), ardia.owner);
        FAKE_FOCUS.set(ardia.page as isize);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, X, true), nowhere);
        assert_eq!(repeated(ardia.page, X), nowhere);
        assert_eq!(
            repeated(ardia.owner, X),
            nowhere,
            "a held X stays with the plugin, even once Ardia's window has the keyboard"
        );
        assert_eq!(sent(ardia.owner, WM_KEYUP, X, true), nowhere);
        assert_eq!(runs.get(), 1);
        assert_eq!(FAKE_FOCUS.get(), ardia.page as isize);
    }

    #[gpui::test]
    fn a_shortcut_that_also_starts_a_chord_runs_late_only_while_its_page_has_the_keyboard(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let (runs, _keys) = plugin_runs(&["ctrl-shift-x", "ctrl-shift-x t"], handle, cx);
        let ardia = hosted();
        let stranger = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        gpui::VisualTestContext::from_window(handle, cx).deactivate_window();
        assert_eq!(cx.update(|cx| cx.active_window()), None);

        let _held = Held::keys(&[VK_CONTROL, VK_LCONTROL, VK_SHIFT]);
        for (keyboard, expected) in [(ardia.page, 1), (stranger.page, 1), (ardia.page_window, 2)] {
            FAKE_FOCUS.set(ardia.page as isize);
            assert!(sent(ardia.page, WM_KEYDOWN, X, true).is_null());
            FAKE_FOCUS.set(keyboard as isize);
            cx.executor()
                .advance_clock(ardia_ui::keybindings::plugins::CHORD_TIMEOUT);
            cx.run_until_parked();
            assert_eq!(runs.get(), expected);
        }
        forget(handle);
    }

    #[gpui::test]
    fn a_waiting_shortcut_ends_when_its_page_cannot_be_watched(cx: &mut gpui::TestAppContext) {
        let handle = browser(cx);
        let (runs, _keys) = plugin_runs(&["ctrl-shift-x", "ctrl-shift-x t"], handle, cx);
        let (made, windows) = std::sync::mpsc::channel();
        let (finish, finished) = std::sync::mpsc::channel::<()>();
        let another_thread = std::thread::spawn(move || {
            let ardia = hosted();
            made.send((ardia.owner as isize, ardia.page as isize))
                .unwrap();
            let _ = finished.recv();
        });
        let (owner, page) = windows.recv().unwrap();
        watch(owner, handle, cx.to_async());
        keyboard_moves(true);
        FAKE_FOCUS.set(page);
        gpui::VisualTestContext::from_window(handle, cx).deactivate_window();

        {
            let _held = Held::keys(&[VK_CONTROL, VK_LCONTROL, VK_SHIFT]);
            assert!(sent(page as HWND, WM_KEYDOWN, X, true).is_null());
        }
        cx.executor()
            .advance_clock(ardia_ui::keybindings::plugins::CHORD_TIMEOUT);
        cx.run_until_parked();
        assert_eq!(runs.get(), 0);
        forget(handle);
        drop(finish);
        another_thread.join().unwrap();
    }

    #[gpui::test]
    fn a_chord_or_a_waiting_shortcut_ends_when_its_page_loses_the_keyboard(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let (runs, _keys) = plugin_runs(&["ctrl-shift-x", "ctrl-shift-x t"], handle, cx);
        let ardia = hosted();
        let sibling = hosted();
        let closing = hosted();
        for page in [&sibling, &closing] {
            unsafe { SetWindowLongPtrW(page.page_window, GWLP_HWNDPARENT, ardia.owner as isize) };
        }
        for window in [
            ardia.page_window,
            ardia.page,
            sibling.page_window,
            closing.page_window,
        ] {
            unsafe { ShowWindow(window, SW_SHOWNOACTIVATE) };
        }
        watch(ardia.owner as isize, handle, cx.to_async());
        KEYBOARD.set(Keyboard::SYSTEM);
        gpui::VisualTestContext::from_window(handle, cx).deactivate_window();
        let focus = |window: HWND| {
            unsafe { SetFocus(window) };
            assert_eq!(unsafe { GetFocus() }, window);
        };
        let start = |page: HWND| {
            let _held = Held::keys(&[VK_CONTROL, VK_LCONTROL, VK_SHIFT]);
            focus(page);
            assert!(sent(page, WM_KEYDOWN, X, true).is_null());
        };
        let wait = |cx: &mut gpui::TestAppContext| {
            cx.executor()
                .advance_clock(ardia_ui::keybindings::plugins::CHORD_TIMEOUT);
            cx.run_until_parked();
        };

        let page = ardia.page_window;
        let another_app = std::ptr::null_mut();
        for (left_for, back_in) in [
            (another_app, page),
            (ardia.owner, page),
            (sibling.page_window, page),
            (sibling.page_window, sibling.page_window),
        ] {
            for types in [true, false] {
                start(page);
                focus(left_for);
                focus(back_in);
                if types {
                    assert_eq!(sent(back_in, WM_KEYDOWN, T, true), back_in);
                }
                wait(cx);
                assert_eq!(runs.get(), 0);
            }
        }

        start(closing.page_window);
        unsafe { DestroyWindow(closing.page_window) };
        focus(page);
        assert_eq!(sent(page, WM_KEYDOWN, T, true), page);
        wait(cx);
        assert_eq!(runs.get(), 0);

        start(page);
        assert!(sent(page, WM_KEYDOWN, T, true).is_null());
        assert_eq!(runs.get(), 1);
        start(page);
        wait(cx);
        assert_eq!(runs.get(), 2);

        for (first, second) in [(ardia.page, page), (page, ardia.page)] {
            runs.set(0);
            start(first);
            focus(second);
            assert!(sent(second, WM_KEYDOWN, T, true).is_null());
            assert_eq!(runs.get(), 1);
            start(first);
            focus(second);
            wait(cx);
            assert_eq!(runs.get(), 2);
            start(first);
            focus(second);
            focus(another_app);
            focus(second);
            wait(cx);
            assert_eq!(runs.get(), 2);
        }
        forget(handle);
    }

    #[gpui::test]
    fn composed_text_in_a_hosted_page_ends_a_started_chord_and_modifiers_do_not(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let (runs, _keys) = plugin_runs(&["ctrl-shift-x t"], handle, cx);
        let ardia = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        FAKE_FOCUS.set(ardia.page as isize);
        let german = keyboard_layout("00000407");
        let layout_before = unsafe { ActivateKeyboardLayout(german, 0) };
        let alt_gr: &[u16] = &[VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU];
        let q = 0x51;
        let dead_circumflex = VK_OEM_5;

        for (between, held, finishes) in [
            (VK_SHIFT, &[][..], true),
            (VK_CAPITAL, &[], true),
            (VK_PROCESSKEY, &[], false),
            (VK_PACKET, &[], false),
            (dead_circumflex, &[], false),
            (q, alt_gr, false),
        ] {
            runs.set(0);
            {
                let _held = Held::keys(&[VK_CONTROL, VK_LCONTROL, VK_SHIFT]);
                assert!(sent(ardia.page, WM_KEYDOWN, X, true).is_null());
            }
            {
                let _held = Held::keys(held);
                assert_eq!(sent(ardia.page, WM_KEYDOWN, between, true), ardia.page);
            }
            assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true).is_null(), finishes);
            assert_eq!(runs.get(), usize::from(finishes));
        }
        unsafe { ActivateKeyboardLayout(layout_before, 0) };
        forget(handle);
    }

    #[gpui::test]
    fn composed_text_in_a_hosted_page_reaches_ardia_only_for_plugin_shortcuts(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let ardia = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        let interruptions = std::rc::Rc::new(Cell::new(0));
        let seen = std::rc::Rc::clone(&interruptions);
        let _seen = cx
            .update_window(handle, |_, window, _| {
                window.on_key_sequence_interrupted(move |_, _| seen.set(seen.get() + 1))
            })
            .expect("the window is open");

        assert_eq!(
            sent(ardia.page, WM_KEYDOWN, VK_PROCESSKEY, true),
            ardia.page
        );
        assert_eq!(interruptions.get(), 0);

        let _plugin = plugin_runs(&["ctrl-shift-x t"], handle, cx);
        assert_eq!(
            sent(ardia.page, WM_KEYDOWN, VK_PROCESSKEY, true),
            ardia.page
        );
        assert_eq!(interruptions.get(), 1);
        forget(handle);
    }

    #[gpui::test]
    fn a_reserved_shortcut_pressed_in_a_hosted_page_goes_to_its_ardia_window(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let ardia = hosted();
        let stranger = hosted();
        let dialog = window(&wide("#32770"), WS_POPUP, std::ptr::null_mut());
        unsafe { SetWindowLongPtrW(dialog, GWLP_HWNDPARENT, ardia.owner as isize) };
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);

        let held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.owner);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, C, true), ardia.page);
        {
            let _shift = Held::keys(&[VK_SHIFT]);
            assert_eq!(sent(ardia.page, WM_KEYDOWN, C, true), ardia.owner);
            assert_eq!(sent(ardia.page, WM_KEYUP, C, true), ardia.owner);
            DEVTOOLS_FOCUSED.set(true);
            for target in [ardia.page, ardia.page_window] {
                assert_eq!(sent(target, WM_KEYDOWN, C, true), target);
                assert_eq!(sent(target, WM_KEYUP, C, true), target);
            }
            DEVTOOLS_FOCUSED.set(false);
        }
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, false), ardia.page);
        assert_eq!(
            sent(stranger.page, WM_KEYDOWN, T, true),
            stranger.page,
            "a page owned by a window Ardia doesn't watch keeps its keys"
        );
        assert_eq!(
            sent(dialog, WM_KEYDOWN, T, true),
            dialog,
            "a dialog Ardia's window owns isn't a page"
        );
        assert_eq!(
            sent(ardia.page_window, WM_KEYDOWN, T, true),
            ardia.owner,
            "the hosted page window the engine gives the keyboard to hands shortcuts over"
        );
        assert_eq!(
            sent(stranger.page_window, WM_KEYDOWN, T, true),
            stranger.page_window
        );
        let chrome_popup = window(&class("Chrome_WidgetWin_1"), WS_POPUP, std::ptr::null_mut());
        unsafe { SetWindowLongPtrW(chrome_popup, GWLP_HWNDPARENT, ardia.page_window as isize) };
        assert_eq!(
            sent(chrome_popup, WM_KEYDOWN, T, true),
            chrome_popup,
            "a Chrome popup the page window owns isn't one of Ardia's page windows"
        );
        unsafe { DestroyWindow(chrome_popup) };
        unsafe { EnableWindow(ardia.owner, 0) };
        assert_eq!(
            sent(ardia.page, WM_KEYDOWN, T, true),
            ardia.page,
            "a window a modal dialog disabled takes nothing"
        );
        unsafe { EnableWindow(ardia.owner, 1) };
        drop(held);
        assert_eq!(
            sent(ardia.page, WM_KEYDOWN, T, true),
            ardia.page,
            "a plain T is typing"
        );

        let _held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        FAKE_FOCUS.set(ardia.page as isize);
        keyboard_moves(false);
        assert_eq!(
            sent(ardia.page, WM_KEYDOWN, T, true),
            ardia.page,
            "a key Ardia's window couldn't take the keyboard for stays with the page"
        );
        keyboard_moves(true);

        forget(handle);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.page);
        PAGE_KEYS.with_borrow(|keys| assert!(keys.hook.is_null()));
        unsafe { DestroyWindow(dialog) };
    }

    #[gpui::test]
    fn alt_space_in_a_hosted_page_opens_its_ardia_windows_menu_once(cx: &mut gpui::TestAppContext) {
        let handle = browser(cx);
        let ardia = hosted();
        let stranger = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        let space = usize::from(VK_SPACE);
        let (alt, held) = (1 << 13, 1 << 14);
        let press = |page: HWND, message, flags| {
            FAKE_FOCUS.set(page as isize);
            delivered(page, message, space, 0x39 | flags, true).1
        };

        for page in [ardia.page, ardia.page_window] {
            assert_eq!(press(page, WM_SYSCHAR, alt), WM_NULL);
            assert_eq!(press(page, WM_SYSCHAR, alt | held), WM_NULL);
            WINDOW_MENUS.with_borrow(|menus| assert!(menus.is_empty(), "never inside the hook"));
            cx.run_until_parked();
            assert_eq!(WINDOW_MENUS.take(), [ardia.owner as isize]);
            assert_eq!(
                FAKE_FOCUS.get(),
                page as isize,
                "the page keeps the keyboard"
            );
        }

        assert_eq!(press(ardia.page, WM_CHAR, 0), WM_CHAR, "a space is typing");
        assert_eq!(press(stranger.page, WM_SYSCHAR, alt), WM_SYSCHAR);
        unsafe { EnableWindow(ardia.owner, 0) };
        assert_eq!(press(ardia.page, WM_SYSCHAR, alt), WM_SYSCHAR);
        unsafe { EnableWindow(ardia.owner, 1) };
        PAGE_KEYS.with_borrow_mut(|keys| {
            keys.claim(
                ardia.owner as isize,
                ardia.page as isize,
                space,
                0x39,
                Route::Redirect(ardia.owner as isize),
                |_| false,
            )
        });
        assert_eq!(
            delivered(ardia.page, WM_SYSCHAR, space, 0x39 | alt, true),
            (ardia.owner, WM_SYSCHAR),
            "Alt+Space bound to a shortcut goes where its key went"
        );
        cx.run_until_parked();
        WINDOW_MENUS.with_borrow(|menus| assert!(menus.is_empty()));

        let enabled = |style| window_menu_items(style).map(|(_, enabled)| enabled);
        assert_eq!(
            enabled(WS_OVERLAPPEDWINDOW),
            [false, true, true, true, true]
        );
        assert_eq!(
            enabled(WS_OVERLAPPEDWINDOW | WS_MAXIMIZE),
            [true, false, false, true, false]
        );
        assert_eq!(
            enabled(WS_CAPTION | WS_SYSMENU),
            [false, true, false, false, false]
        );
        forget(handle);
    }

    #[gpui::test]
    fn win_and_an_arrow_in_a_page_act_on_its_ardia_window(cx: &mut gpui::TestAppContext) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_UP;
        let handle = browser(cx);
        let ardia = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        FAKE_FOCUS.set(ardia.page as isize);
        let windows_key = |message| {
            snapping::note(message, FAKE_FOCUS.get() as HWND, usize::from(VK_LWIN));
        };
        snapping::arrange_without_a_hook(0);

        windows_key(WM_KEYDOWN);
        assert_eq!(FAKE_FOCUS.get(), ardia.page as isize);
        snapping::arrange_without_a_hook(u32::from(T));
        assert_eq!(FAKE_FOCUS.get(), ardia.page as isize, "Win+T is not ours");
        windows_key(WM_KEYUP);
        assert_eq!(FAKE_FOCUS.get(), ardia.page as isize);

        windows_key(WM_KEYDOWN);
        snapping::arrange_without_a_hook(u32::from(VK_UP));
        assert_eq!(FAKE_FOCUS.get(), ardia.owner as isize);
        windows_key(WM_KEYDOWN);
        snapping::arrange_without_a_hook(u32::from(VK_UP));
        assert_eq!(FAKE_FOCUS.get(), ardia.owner as isize);
        windows_key(WM_KEYUP);
        assert_eq!(
            FAKE_FOCUS.get(),
            ardia.page as isize,
            "the page types again"
        );

        windows_key(WM_KEYDOWN);
        snapping::arrange_without_a_hook(u32::from(VK_UP));
        FAKE_FOCUS.set(0);
        windows_key(WM_KEYUP);
        assert_eq!(FAKE_FOCUS.get(), 0, "another window took the keyboard");

        snapping::arrange_without_a_hook(u32::from(VK_UP));
        assert_eq!(FAKE_FOCUS.get(), 0, "an arrow alone does nothing");
        forget(handle);
    }

    #[gpui::test]
    fn alt_f4_in_a_hosted_page_closes_its_ardia_window(cx: &mut gpui::TestAppContext) {
        let handle = browser(cx);
        let ardia = hosted();
        let stranger = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        let close = (SC_CLOSE as WPARAM, 0isize);

        for page in [ardia.page, ardia.page_window] {
            FAKE_FOCUS.set(page as isize);
            let alt = Held::keys(&[VK_MENU]);
            assert_eq!(
                sent_with_alt(page, WM_SYSKEYDOWN, VK_F4, true),
                (page, WM_SYSKEYDOWN),
                "a key held since another window had the keyboard doesn't act on this one"
            );
            assert_eq!(
                sent_with_alt(page, WM_SYSKEYDOWN, VK_SPACE, false),
                (page, WM_SYSKEYDOWN),
                "Windows opens no menu for an inactive window, so Alt+Space stays the page's"
            );
            assert!(queued_for(ardia.owner, WM_SYSCOMMAND).is_empty());
            for (message, repeat, commands) in [
                (WM_SYSKEYDOWN, false, vec![close]),
                (WM_SYSKEYDOWN, true, vec![]),
                (WM_SYSKEYUP, false, vec![]),
                (WM_SYSKEYDOWN, false, vec![close]),
            ] {
                assert_eq!(sent_with_alt(page, message, VK_F4, repeat).1, WM_NULL);
                assert_eq!(queued_for(ardia.owner, WM_SYSCOMMAND), commands);
            }
            cx.run_until_parked();
            assert_eq!(
                FAKE_FOCUS.get(),
                page as isize,
                "the page keeps the keyboard, so a cancelled close leaves it typing"
            );
            drop(alt);
            for message in [WM_KEYDOWN, WM_KEYUP] {
                assert_eq!(
                    delivered(page, message, usize::from(VK_F4), scan_for(VK_F4), true),
                    (page, message),
                    "the last release was missed, and a plain F4 is still the page's"
                );
            }
        }

        let _alt = Held::keys(&[VK_MENU]);
        {
            let _control = Held::keys(&[VK_CONTROL]);
            assert_eq!(
                sent_with_alt(ardia.page, WM_SYSKEYDOWN, VK_F4, false),
                (ardia.page, WM_SYSKEYDOWN),
                "Ctrl+Alt+F4 is the page's"
            );
        }
        unsafe { EnableWindow(ardia.owner, 0) };
        for page in [stranger.page, ardia.page] {
            assert_eq!(
                sent_with_alt(page, WM_SYSKEYDOWN, VK_F4, false),
                (page, WM_SYSKEYDOWN),
                "an unwatched window and one a modal dialog disabled take nothing"
            );
        }
        unsafe { EnableWindow(ardia.owner, 1) };
        for window in [stranger.owner, ardia.owner, ardia.page_window, ardia.page] {
            assert!(queued_for(window, WM_SYSCOMMAND).is_empty());
        }
        forget(handle);
    }

    thread_local! {
        static PAGE_ESCAPES: Cell<usize> = const { Cell::new(0) };
    }

    struct Recovering {
        focus: gpui::FocusHandle,
    }

    impl Render for Recovering {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
                .key_context("ArdiaWindow BrowserWindow")
                .track_focus(&self.focus)
                .on_action(|action: &ardia_ui::keybindings::RunReservedCommand, _, _| {
                    if action.id.as_ref() == ardia_ui::keybindings::PAGE_ESCAPE_COMMAND {
                        PAGE_ESCAPES.set(PAGE_ESCAPES.get() + 1);
                    }
                })
        }
    }

    #[gpui::test]
    fn an_inert_page_redirects_plain_escape_and_its_release_to_the_overlay(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let ardia = hosted();
        let id = ardia_state::WindowId::from("held-for-escape");
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        crate::page_inert::hold(std::sync::Weak::new(), id.clone(), ardia.owner as isize);
        {
            let _shift = Held::keys(&[VK_SHIFT]);
            assert_eq!(sent(ardia.page, WM_KEYDOWN, VK_ESCAPE, true), ardia.page);
        }
        assert_eq!(sent(ardia.page, WM_KEYDOWN, VK_ESCAPE, true), ardia.owner);
        crate::page_inert::release(&id);
        assert_eq!(sent(ardia.page, WM_KEYUP, VK_ESCAPE, true), ardia.owner);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, VK_ESCAPE, true), ardia.page);
        forget(handle);
    }

    #[gpui::test]
    fn a_plain_escape_in_a_hosted_page_feeds_chrome_recovery_only_while_recoverable(
        cx: &mut gpui::TestAppContext,
    ) {
        use ardia_ui::chrome_slots::{Composition, Contribution, SlotId};
        cx.update(ardia_ui::keybindings::bind_defaults);
        let handle: AnyWindowHandle = cx
            .add_window(|window, cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                Recovering { focus }
            })
            .into();
        cx.run_until_parked();
        let ardia = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        PAGE_ESCAPES.set(0);

        assert_eq!(sent(ardia.page, WM_KEYDOWN, VK_ESCAPE, true), ardia.page);
        cx.run_until_parked();
        assert_eq!(
            PAGE_ESCAPES.get(),
            0,
            "with no plugin chrome to recover, Escape belongs to the page alone"
        );

        let slot = cx.update(|cx| {
            ardia_ui::chrome_slots::register(
                Contribution::new("p", SlotId::SidebarFooter, Composition::Append, |_, _| {
                    gpui::div().into_any_element()
                }),
                cx,
            )
        });
        assert_eq!(sent(ardia.page, WM_KEYDOWN, VK_ESCAPE, true), ardia.page);
        cx.run_until_parked();
        assert_eq!(
            PAGE_ESCAPES.get(),
            0,
            "an incognito window has no plugin chrome of its own to recover, whatever other windows show"
        );
        ardia_ui::chrome_slots::note_recoverable_window(handle.window_id(), true);
        for _ in 0..3 {
            assert_eq!(
                sent(ardia.page, WM_KEYDOWN, VK_ESCAPE, true),
                ardia.page,
                "the page still gets every Escape"
            );
        }
        cx.run_until_parked();
        assert_eq!(
            PAGE_ESCAPES.get(),
            3,
            "each Escape also counts toward chrome recovery"
        );
        assert_eq!(repeated(ardia.page, VK_ESCAPE), ardia.page);
        {
            let _held = Held::keys(&[VK_SHIFT]);
            assert_eq!(sent(ardia.page, WM_KEYDOWN, VK_ESCAPE, true), ardia.page);
        }
        cx.run_until_parked();
        assert_eq!(
            PAGE_ESCAPES.get(),
            3,
            "a held or modified Escape never counts"
        );
        let (runs, _keys) = plugin_runs(&["ctrl-shift-x escape"], handle, cx);
        {
            let _held = Held::keys(&[VK_CONTROL, VK_LCONTROL, VK_SHIFT]);
            assert!(sent(ardia.page, WM_KEYDOWN, X, true).is_null());
        }
        assert!(sent(ardia.page, WM_KEYDOWN, VK_ESCAPE, true).is_null());
        cx.run_until_parked();
        assert_eq!(runs.get(), 1);
        assert_eq!(
            PAGE_ESCAPES.get(),
            4,
            "an Escape that finishes a plugin chord counts too"
        );
        assert!(cx.update(|cx| slot.dispose(cx)));
        ardia_ui::chrome_slots::note_recoverable_window(handle.window_id(), false);
        forget(handle);
    }

    #[gpui::test]
    fn a_key_let_go_over_a_page_is_a_new_one_when_it_is_held_again(cx: &mut gpui::TestAppContext) {
        let (closing, behind) = (browser(cx), browser(cx));
        let ardia = hosted();
        watch(ardia.owner as isize, behind, cx.to_async());
        let runs = |cx: &mut gpui::TestAppContext, window: AnyWindowHandle, is_held| {
            let press = gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse("t").expect("a key"),
                is_held,
                prefer_character_input: false,
            });
            gpui::dispatch_native_key(false, vec![format!("virtual key {T}")], || {
                cx.update_window(window, |_, window, cx| {
                    window.dispatch_event(press, cx).propagate
                })
            })
            .expect("the window is open")
        };
        assert!(runs(cx, closing, false));
        cx.update_window(closing, |_, window, _| window.remove_window())
            .expect("the window is open");
        assert!(
            !runs(cx, behind, true),
            "still held since its window closed"
        );
        sent(ardia.page, WM_KEYUP, T, true);
        assert!(runs(cx, behind, true), "held again, pressed over the page");
        forget(behind);
    }

    #[gpui::test]
    fn a_claimed_key_is_released_where_it_went_and_its_modifiers_reach_ardia(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let ardia = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);

        let held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, VK_TAB, true), ardia.owner);
        drop(held);
        assert_eq!(
            typed(ardia.page, '\t', VK_TAB),
            ardia.owner,
            "a character the claimed key types never reaches the page"
        );
        assert_eq!(
            sent(ardia.page, WM_KEYUP, VK_TAB, true),
            ardia.owner,
            "the page never saw Tab go down, so it doesn't see it come up"
        );
        assert_eq!(
            sent(ardia.page, WM_KEYUP, VK_TAB, true),
            ardia.page,
            "a second release has no claim left"
        );
        assert_eq!(
            sent(ardia.page, WM_KEYUP, VK_CONTROL, true),
            ardia.page,
            "the page saw Control go down, so it sees it come up"
        );
        assert_eq!(
            copies_queued_for(ardia.owner, WM_KEYUP),
            1,
            "and Ardia's window hears it too, so the tab switcher can commit"
        );
        assert_eq!(typed(ardia.page, 'a', 0x41), ardia.page);

        let held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.owner);
        drop(held);
        assert_eq!(
            sent(ardia.owner, WM_KEYUP, VK_CONTROL, true),
            ardia.owner,
            "a release that reaches Ardia's window itself needs no copy"
        );
        assert_eq!(copies_queued_for(ardia.owner, WM_KEYUP), 0);
        assert_eq!(sent(ardia.owner, WM_KEYUP, T, true), ardia.owner);
        forget(handle);
    }

    #[gpui::test]
    fn a_held_claimed_key_repeats_to_ardia_and_a_release_missed_elsewhere_expires(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let ardia = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);

        let held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.owner);
        drop(held);
        assert_eq!(
            repeated(ardia.page, T),
            ardia.owner,
            "T held down after Control came up keeps repeating where it went"
        );
        assert_eq!(
            repeated(ardia.owner, T),
            ardia.owner,
            "a repeat that already reaches Ardia's window is left alone"
        );

        assert_eq!(
            sent(ardia.page, WM_KEYDOWN, T, true),
            ardia.page,
            "T came up in another app, so this fresh press is typing in the page"
        );
        assert_eq!(
            typed(ardia.page, 't', T),
            ardia.page,
            "and the t it types reaches the page"
        );
        assert_eq!(sent(ardia.page, WM_KEYUP, T, true), ardia.page);
        forget(handle);
    }

    #[gpui::test]
    fn typing_another_key_while_a_claimed_key_is_held_still_reaches_the_page(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let ardia = hosted();
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);

        let held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.owner);
        drop(held);
        assert_eq!(
            typed(ardia.page, 'x', 0x58),
            ardia.page,
            "Control let go and X pressed while T is still down: the x is the page's"
        );
        assert_eq!(
            typed(ardia.page, 't', T),
            ardia.owner,
            "a t the held, claimed key repeats never reaches the page"
        );
        assert_eq!(sent(ardia.page, WM_KEYUP, T, true), ardia.owner);
        assert_eq!(
            typed(ardia.page, 't', T),
            ardia.page,
            "once T is up, a new t is typing again"
        );
        forget(handle);
    }

    #[gpui::test]
    fn the_page_gets_the_keyboard_back_unless_the_command_took_it(cx: &mut gpui::TestAppContext) {
        let handle = browser(cx);
        let ardia = hosted();
        unsafe { ShowWindow(ardia.page_window, SW_SHOWNOACTIVATE) };
        unsafe { ShowWindow(ardia.page, SW_SHOWNOACTIVATE) };
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);

        let held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.owner);
        assert_eq!(FAKE_FOCUS.get(), ardia.owner as isize);
        cx.run_until_parked();
        assert_eq!(
            FAKE_FOCUS.get(),
            ardia.page as isize,
            "a command that took nothing for itself (Copy URL) leaves the page typing"
        );

        unsafe { ShowWindow(ardia.page_window, SW_HIDE) };
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.owner);
        cx.run_until_parked();
        assert_eq!(
            FAKE_FOCUS.get(),
            ardia.owner as isize,
            "a page hidden meanwhile (Close Tab) doesn't take the keyboard back"
        );

        unsafe { ShowWindow(ardia.page_window, SW_SHOWNOACTIVATE) };
        FAKE_FOCUS.set(ardia.page as isize);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.owner);
        cx.update_window(handle, |_, window, cx| {
            let field = cx.focus_handle();
            window.focus(&field, cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            FAKE_FOCUS.get(),
            ardia.owner as isize,
            "a command that focused a field (the command bar) keeps the keyboard"
        );
        drop(held);
        forget(handle);
    }

    #[gpui::test]
    fn a_reserved_shortcut_pressed_in_an_extension_view_goes_to_its_ardia_window_and_back(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let ardia = hosted();
        let host = window(&wide("STATIC"), WS_CHILD, ardia.owner);
        let view = window(&class("Chrome_WidgetWin_1"), WS_CHILD, host);
        let inner = window(&class(PAGE_CLASS), WS_CHILD, view);
        for shown in [ardia.owner, host, view, inner] {
            unsafe { ShowWindow(shown, SW_SHOWNOACTIVATE) };
        }
        keyboard_moves(true);
        let held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        assert_eq!(
            sent(view, WM_KEYDOWN, T, true),
            view,
            "a view in a window Ardia doesn't watch keeps its keys"
        );
        watch(ardia.owner as isize, handle, cx.to_async());

        for target in [view, inner] {
            FAKE_FOCUS.set(target as isize);
            assert!(
                !page_has_keyboard_in(handle),
                "an extension view isn't a page"
            );
            assert_eq!(sent(target, WM_KEYDOWN, T, true), ardia.owner);
            assert_eq!(repeated(target, T), ardia.owner);
            assert_eq!(typed(target, 't', T), ardia.owner);
            assert_eq!(sent(target, WM_KEYUP, T, true), ardia.owner);
            assert_eq!(FAKE_FOCUS.get(), ardia.owner as isize);
            cx.run_until_parked();
            assert_eq!(
                FAKE_FOCUS.get(),
                target as isize,
                "a command that took nothing for itself leaves the view typing"
            );
        }
        unsafe { EnableWindow(ardia.owner, 0) };
        assert_eq!(sent(view, WM_KEYDOWN, T, true), view);
        unsafe { EnableWindow(ardia.owner, 1) };

        assert_eq!(sent(view, WM_KEYDOWN, T, true), ardia.owner);
        cx.update_window(handle, |_, window, cx| {
            let field = cx.focus_handle();
            window.focus(&field, cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            FAKE_FOCUS.get(),
            ardia.owner as isize,
            "a command that focused a field (the command bar) keeps the keyboard"
        );
        assert_eq!(sent(ardia.owner, WM_KEYUP, T, true), ardia.owner);
        drop(held);

        assert_eq!(sent(view, WM_KEYDOWN, T, true), view, "a plain T is typing");
        assert_eq!(typed(view, 't', T), view);
        assert_eq!(sent(view, WM_KEYUP, T, true), view);
        let id = ardia_state::WindowId::from("held-behind-a-popup");
        crate::page_inert::hold(std::sync::Weak::new(), id.clone(), ardia.owner as isize);
        assert_eq!(
            sent(view, WM_KEYDOWN, VK_ESCAPE, true),
            view,
            "a popup's own Escape stays with it even while the page under it is held"
        );
        crate::page_inert::release(&id);
        forget(handle);
    }

    fn hooked() -> bool {
        PAGE_KEYS.with_borrow(|keys| !keys.snap.hook.is_null())
    }

    fn pressed(over: &Hosted, key: u16, message: u32) {
        if let Some(side) = WINDOWS_KEYS.iter().position(|windows| *windows == key) {
            let mut down = WINDOWS_KEYS_DOWN.get();
            down[side] = message == WM_KEYDOWN;
            WINDOWS_KEYS_DOWN.set(down);
        }
        if hooked() {
            let mut event: KBDLLHOOKSTRUCT = unsafe { std::mem::zeroed() };
            event.vkCode = u32::from(key);
            let event = &raw const event as LPARAM;
            unsafe { snap_hook(HC_ACTION as i32, message as WPARAM, event) };
        }
        if WINDOWS_KEYS.contains(&key) {
            sent(over.page, message, key, true);
        }
    }

    fn wait(time: Duration, cx: &mut gpui::TestAppContext) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    #[derive(Clone, Copy, Debug)]
    enum Step {
        WindowsDown(usize),
        WindowsUp(usize),
        Shift,
        Arrow,
        ClipboardOrEmoji,
        AnotherWindowOpensAndCloses,
        Settles,
        LimitPasses,
    }

    #[derive(Default)]
    struct Expected {
        windows_down: [bool; 2],
        hooked: bool,
        window_holds: bool,
        left: Duration,
    }

    impl Expected {
        fn after(&mut self, step: Step) {
            let passes = match step {
                Step::WindowsDown(side) => {
                    self.windows_down[side] = true;
                    self.hooked = true;
                    self.left = SNAP_LIMIT;
                    return;
                }
                Step::WindowsUp(side) => {
                    self.windows_down[side] = false;
                    if self.windows_down[1 - side] {
                        return;
                    }
                    self.hooked = false;
                    if self.window_holds {
                        self.left = SNAP_SETTLES;
                    }
                    return;
                }
                Step::Arrow => {
                    self.window_holds |= self.hooked;
                    return;
                }
                Step::Shift | Step::ClipboardOrEmoji | Step::AnotherWindowOpensAndCloses => return,
                Step::Settles => SNAP_SETTLES,
                Step::LimitPasses => SNAP_LIMIT,
            };
            self.left = self.left.saturating_sub(passes);
            if self.left.is_zero() {
                (self.hooked, self.window_holds) = (false, false);
            }
        }
    }

    #[gpui::test]
    fn no_order_of_windows_key_presses_and_waits_strands_the_keyboard(
        cx: &mut gpui::TestAppContext,
    ) {
        const STEPS: [Step; 10] = [
            Step::WindowsDown(0),
            Step::WindowsDown(1),
            Step::WindowsUp(0),
            Step::WindowsUp(1),
            Step::Shift,
            Step::Arrow,
            Step::ClipboardOrEmoji,
            Step::AnotherWindowOpensAndCloses,
            Step::Settles,
            Step::LimitPasses,
        ];
        const LENGTH: u32 = 5;
        let (handle, other_handle) = (browser(cx), browser(cx));
        let (ardia, other) = (hosted(), hosted());
        unsafe { ShowWindow(ardia.page_window, SW_SHOWNOACTIVATE) };
        unsafe { ShowWindow(ardia.page, SW_SHOWNOACTIVATE) };
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        FAKE_FOCUS.set(ardia.page as isize);
        let tap = |key: u16| {
            pressed(&ardia, key, WM_KEYDOWN);
            pressed(&ardia, key, WM_KEYUP);
        };
        for order in 0..STEPS.len().pow(LENGTH) {
            let steps: Vec<Step> = (0..LENGTH)
                .map(|at| STEPS[order / STEPS.len().pow(at) % STEPS.len()])
                .collect();
            let mut expected = Expected::default();
            for (at, step) in steps.iter().enumerate() {
                match step {
                    Step::WindowsDown(side) => pressed(&ardia, WINDOWS_KEYS[*side], WM_KEYDOWN),
                    Step::WindowsUp(side) => pressed(&ardia, WINDOWS_KEYS[*side], WM_KEYUP),
                    Step::Shift => tap(VK_SHIFT),
                    Step::Arrow => tap(VK_RIGHT),
                    Step::ClipboardOrEmoji => {
                        tap(0x56);
                        tap(0xBE);
                    }
                    Step::AnotherWindowOpensAndCloses => {
                        watch(other.owner as isize, other_handle, cx.to_async());
                        forget(other_handle);
                    }
                    Step::Settles => wait(SNAP_SETTLES, cx),
                    Step::LimitPasses => wait(SNAP_LIMIT, cx),
                }
                expected.after(*step);
                let holds = FAKE_FOCUS.get() == ardia.owner as isize;
                assert_eq!(
                    (holds, hooked()),
                    (expected.window_holds, expected.hooked),
                    "step {at} of {steps:?}"
                );
            }
            for key in WINDOWS_KEYS {
                pressed(&ardia, key, WM_KEYUP);
            }
            wait(SNAP_LIMIT, cx);
            assert!(!hooked(), "after {steps:?}");
            assert_eq!(FAKE_FOCUS.get(), ardia.page as isize, "after {steps:?}");
        }
        forget(handle);
    }

    #[test]
    fn after_a_snap_only_the_page_that_is_shown_gets_the_keyboard() {
        let [a, b, c] = ["a", "b", "c"].map(TabId::new);
        for case in 0..2 * 2 * 2 * 2 * 4 {
            let before = [&a, &b][case % 2];
            let shown = [&a, &b][case / 2 % 2];
            let (held_by_its_window, its_window_shows) = (case / 4 % 2 == 0, case / 8 % 2 == 0);
            let asked = [None, Some(&a), Some(&b), Some(&c)][case / 16];
            let next = next_page(before, held_by_its_window, its_window_shows, shown, asked);
            let was_asked_for = asked == Some(shown);
            let same = before == shown && its_window_shows;
            let expected = match (same, held_by_its_window, was_asked_for) {
                (true, true, _) | (true, false, false) => NextPage::TheSameWindow,
                (_, _, true) => NextPage::TheOneAskedFor,
                (false, _, false) => NextPage::None,
            };
            assert_eq!(next, expected, "case {case}");
        }
    }

    #[gpui::test]
    fn a_snap_key_over_a_page_puts_its_window_in_front_until_the_windows_key_is_up(
        cx: &mut gpui::TestAppContext,
    ) {
        use ardia_ui::UiHost;
        let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
            ardia_state::ids::IdGen::with_launch("page-keys-windows-key"),
        ));
        let window_id = store
            .dispatch(ardia_state::Action::OpenWindow {
                kind: ardia_state::windows::WindowKind::Main,
                profile: None,
                url: Some("https://first.test/".into()),
                frame: None,
            })
            .expect("the store opens a window")
            .window
            .expect("the open names its window");
        let tab = store
            .read(|state| {
                state
                    .active_tab(window_id.as_str())
                    .map(|tab| tab.id.clone())
            })
            .expect("the window's tab");
        let app = crate::AppCoordinator::new(
            store,
            std::sync::Arc::new(ardia_engine::MockBrowserEngine::started()),
            crate::coordinator::CoordinatorConfig {
                scratch: true,
                ..Default::default()
            },
        );
        crate::popup_host::install(&app);
        let (handle, other_handle) = (browser(cx), browser(cx));
        app.register_gpui_window(window_id.clone(), handle);
        let (ardia, other) = (hosted(), hosted());
        for (hosted, handle) in [(&ardia, handle), (&other, other_handle)] {
            unsafe { ShowWindow(hosted.page_window, SW_SHOWNOACTIVATE) };
            unsafe { ShowWindow(hosted.page, SW_SHOWNOACTIVATE) };
            watch(hosted.owner as isize, handle, cx.to_async());
        }
        keyboard_moves(true);
        let (page, owner) = (ardia.page as isize, ardia.owner as isize);
        FAKE_FOCUS.set(page);
        pressed(&ardia, VK_LWIN, WM_KEYDOWN);
        pressed(&ardia, 0x56, WM_KEYDOWN);
        pressed(&ardia, 0x56, WM_KEYUP);
        assert_eq!(FAKE_FOCUS.get(), page, "Win+V moves nothing");
        assert!(hooked());
        assert!(page_may_focus(&app, &tab).is_some());
        pressed(&ardia, VK_SHIFT, WM_KEYDOWN);
        pressed(&ardia, VK_LEFT, WM_KEYDOWN);
        assert_eq!(FAKE_FOCUS.get(), owner);
        assert!(
            page_may_focus(&app, &tab).is_none(),
            "Ardia doesn't focus the page while the Windows key is down"
        );
        pressed(&ardia, VK_LWIN, WM_KEYUP);
        assert!(!hooked());
        assert_eq!(FAKE_FOCUS.get(), owner, "the snap settles first");
        wait(SNAP_SETTLES, cx);
        assert_eq!(
            FAKE_FOCUS.get(),
            page,
            "then the page's window gets it back, so docked DevTools keep it too"
        );
        assert!(page_may_focus(&app, &tab).is_some());

        app.dispatch_action(ardia_state::Action::OpenSplitPane {
            window: window_id.clone(),
            side: ardia_state::splits::SplitSide::Right,
            url: Some("https://second.test/".into()),
        })
        .expect("a second pane");
        let active = || {
            let state = app.store().snapshot();
            state
                .active_tab(window_id.as_str())
                .expect("a pane")
                .id
                .clone()
        };
        let next_pane = || {
            app.dispatch_action(ardia_state::Action::FocusPane {
                window: window_id.clone(),
                delta: 1,
            })
            .expect("the other pane");
            active()
        };
        let first = active();
        pressed(&ardia, VK_LWIN, WM_KEYDOWN);
        pressed(&ardia, VK_LEFT, WM_KEYDOWN);
        let second = next_pane();
        assert_ne!(first, second);
        assert!(page_may_focus(&app, &second).is_none());
        pressed(&ardia, VK_LWIN, WM_KEYUP);
        wait(SNAP_SETTLES, cx);
        assert_eq!(
            FAKE_FOCUS.get(),
            owner,
            "the pane that was left is still in sight, and gets no more keys"
        );
        assert!(
            page_may_focus(&app, &second).is_some(),
            "and the chosen pane can have them"
        );
        FAKE_FOCUS.set(page);
        pressed(&ardia, VK_LWIN, WM_KEYDOWN);
        pressed(&ardia, VK_LEFT, WM_KEYDOWN);
        next_pane();
        assert_eq!(next_pane(), second);
        assert!(page_may_focus(&app, &second).is_none());
        pressed(&ardia, VK_LWIN, WM_KEYUP);
        wait(SNAP_SETTLES, cx);
        assert_eq!(
            FAKE_FOCUS.get(),
            owner,
            "a switch can start before the arrow, so in a split the asked pane counts"
        );
        FAKE_FOCUS.set(page);
        DEVTOOLS_FOCUSED.set(true);
        pressed(&ardia, VK_LWIN, WM_KEYDOWN);
        pressed(&ardia, VK_LEFT, WM_KEYDOWN);
        assert!(page_may_focus(&app, &second).is_none());
        pressed(&ardia, VK_LWIN, WM_KEYUP);
        wait(SNAP_SETTLES, cx);
        assert_eq!(FAKE_FOCUS.get(), page, "docked DevTools keep it in a split");
        DEVTOOLS_FOCUSED.set(false);

        pressed(&ardia, VK_LWIN, WM_KEYDOWN);
        WINDOWS_KEYS_DOWN.set([false; 2]);
        assert!(hooked(), "the lock screen hides the Windows key's release");
        pressed(&ardia, VK_LEFT, WM_KEYDOWN);
        assert_eq!(FAKE_FOCUS.get(), page, "so a later arrow is the page's");
        assert!(!hooked());

        pressed(&ardia, VK_LWIN, WM_KEYDOWN);
        wait(SNAP_LIMIT, cx);
        assert!(!hooked(), "a press never keeps the hook past its limit");

        pressed(&ardia, VK_LWIN, WM_KEYDOWN);
        pressed(&ardia, VK_UP, WM_KEYDOWN);
        assert_eq!(FAKE_FOCUS.get(), owner);
        FAKE_FOCUS.set(other.page as isize);
        pressed(&other, VK_UP, WM_KEYDOWN);
        assert_eq!(FAKE_FOCUS.get(), other.owner as isize);
        assert!(
            page_may_focus(&app, &tab).is_some(),
            "the window left behind can focus its page again"
        );
        pressed(&other, VK_LWIN, WM_KEYUP);
        wait(SNAP_SETTLES, cx);
        assert_eq!(FAKE_FOCUS.get(), other.page as isize);

        FAKE_FOCUS.set(page);
        pressed(&ardia, VK_LWIN, WM_KEYDOWN);
        pressed(&ardia, VK_UP, WM_KEYDOWN);
        forget(handle);
        assert!(!hooked());
        wait(SNAP_LIMIT, cx);
        assert_eq!(FAKE_FOCUS.get(), owner, "a closed window is owed nothing");
        forget(other_handle);
    }

    fn open_switcher() -> String {
        use ardia_state::actions::NewTab;
        use ardia_state::ids::IdGen;
        use ardia_state::windows::WindowKind;
        use ardia_state::{Action, BrowserState, BrowserStore};
        use ardia_ui::sidebar::tab_switcher::{Step, is_open, step};

        let store = BrowserStore::in_memory(
            BrowserState::default(),
            IdGen::with_launch("page-keys-switcher"),
        );
        store
            .dispatch_at(
                Action::OpenWindow {
                    kind: WindowKind::Main,
                    profile: None,
                    url: Some("https://first.test/".into()),
                    frame: None,
                },
                1_000_000,
            )
            .expect("a window");
        let shown = store
            .read(|state| state.windows.keys().next().cloned())
            .expect("the window");
        store
            .dispatch_at(
                Action::NewTab {
                    window: shown.clone(),
                    tab: NewTab {
                        url: Some("https://second.test/".into()),
                        ..NewTab::default()
                    },
                },
                1_001_000,
            )
            .expect("a second tab");
        store
            .dispatch_at(
                Action::UpdateSettings {
                    patch: ardia_state::settings::SettingsPatch::new()
                        .set("tabSwitcherOrder", "inOrder"),
                    from_sync: false,
                },
                1_002_000,
            )
            .expect("in-order switching");
        let state = store.snapshot();
        let opened = step(&state, shown.as_str(), false, std::time::Instant::now());
        assert!(matches!(opened, Step::Opened));
        assert!(is_open(shown.as_str()));
        shown.as_str().to_owned()
    }

    #[gpui::test]
    fn a_tab_switcher_opened_from_a_page_keeps_the_keyboard_until_it_closes(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = browser(cx);
        let ardia = hosted();
        unsafe { ShowWindow(ardia.page_window, SW_SHOWNOACTIVATE) };
        unsafe { ShowWindow(ardia.page, SW_SHOWNOACTIVATE) };
        watch(ardia.owner as isize, handle, cx.to_async());
        keyboard_moves(true);
        let switcher = open_switcher();
        cx.update_window(handle, |_, window, _| {
            ardia_ui::sidebar::tab_switcher::hold_keys_in(
                window.window_handle().window_id(),
                &switcher,
            );
        })
        .unwrap();

        let held = Held::keys(&[VK_CONTROL, VK_LCONTROL]);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, VK_TAB, true), ardia.owner);
        cx.run_until_parked();
        assert_eq!(
            FAKE_FOCUS.get(),
            ardia.owner as isize,
            "the switcher Ctrl+Tab opened keeps the keyboard, so it sees Ctrl come up and commits"
        );
        assert_eq!(sent(ardia.owner, WM_KEYUP, VK_TAB, true), ardia.owner);

        ardia_ui::sidebar::tab_switcher::cancel(&switcher);
        FAKE_FOCUS.set(ardia.page as isize);
        assert_eq!(sent(ardia.page, WM_KEYDOWN, T, true), ardia.owner);
        cx.run_until_parked();
        assert_eq!(
            FAKE_FOCUS.get(),
            ardia.page as isize,
            "once the switcher is gone, a command that took nothing gives the page its keyboard back"
        );
        drop(held);
        ardia_ui::sidebar::tab_switcher::forget_window(&switcher);
        forget(handle);
    }

    #[gpui::test]
    fn closing_the_last_browser_window_takes_the_key_hook_out(cx: &mut gpui::TestAppContext) {
        use ardia_ui::UiHost;
        let store = std::sync::Arc::new(crate::test_fixtures::fresh_store(
            ardia_state::ids::IdGen::with_launch("page-keys-close"),
        ));
        let window_id = store
            .dispatch(ardia_state::Action::OpenWindow {
                kind: ardia_state::windows::WindowKind::Main,
                profile: None,
                url: None,
                frame: None,
            })
            .expect("the store opens a window")
            .window
            .expect("the open names its window");
        let coordinator = crate::coordinator::AppCoordinator::new(
            store,
            std::sync::Arc::new(ardia_engine::MockBrowserEngine::started()),
            crate::coordinator::CoordinatorConfig {
                scratch: true,
                ..Default::default()
            },
        );
        let handle = browser(cx);
        let ardia = hosted();
        coordinator.register_gpui_window(window_id.clone(), handle);
        watch(ardia.owner as isize, handle, cx.to_async());
        PAGE_KEYS.with_borrow(|keys| assert!(!keys.hook.is_null()));

        coordinator.unregister_gpui_window(window_id);
        assert!(!watches(handle), "the closed window is no longer watched");
        PAGE_KEYS.with_borrow(|keys| {
            assert!(keys.hook.is_null(), "with no window left the hook is out")
        });
    }

    fn keyboard_layout(id: &str) -> HKL {
        let layout = unsafe { LoadKeyboardLayoutW(wide(id).as_ptr(), KLF_NOTELLSHELL) };
        assert!(!layout.is_null(), "layout {id} loads");
        layout
    }

    fn with_alt_gr(layout: HKL, key: u16, keys: &[u16]) -> bool {
        let mut state = [0u8; 256];
        for held in keys {
            state[usize::from(*held)] = 0x80;
        }
        let scan = unsafe { MapVirtualKeyExW(u32::from(key), MAPVK_VK_TO_VSC, layout) };
        alt_gr_types_text_on(layout, &state, u32::from(key), scan)
    }

    #[test]
    fn right_alt_is_alt_gr_only_where_the_layout_types_with_it() {
        let alt_gr = [VK_CONTROL, VK_LCONTROL, VK_MENU, VK_RMENU];
        let german = keyboard_layout("00000407");
        let q = 0x51;
        assert!(
            with_alt_gr(german, q, &alt_gr),
            "AltGr+Q types @ on a German layout, so it stays with the page"
        );
        assert!(
            !with_alt_gr(german, q, &[VK_MENU, VK_RMENU]),
            "right Alt without the Control Windows adds for AltGr is plain Alt"
        );
        let us = keyboard_layout("00000409");
        assert!(
            !with_alt_gr(us, q, &alt_gr),
            "on a US layout right Alt types nothing, so Ctrl+Alt+Q can be a shortcut"
        );
        assert!(!with_alt_gr(us, T, &alt_gr));
    }
}
