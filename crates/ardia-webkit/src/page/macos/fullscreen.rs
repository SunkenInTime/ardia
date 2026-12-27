use super::*;

fn fullscreen_state_of(web: &WKWebView) -> isize {
    if !responds(web, sel!(fullscreenState)) {
        return 0;
    }
    unsafe { msg_send![web, fullscreenState] }
}

pub(super) fn fullscreen_state(web: &WKWebView) -> FullscreenState {
    FullscreenState::from_raw(fullscreen_state_of(web))
}

fn fullscreen_window_of(web: &WKWebView) -> Option<Retained<AnyObject>> {
    if fullscreen_state_of(web) == 0 {
        return None;
    }
    unsafe {
        let superview: Option<Retained<AnyObject>> = msg_send![web, superview];
        let superview = superview?;
        if NSString::from_class(superview.class()).to_string() == "GPUINativeViewContainer" {
            return None;
        }
        let window: Option<Retained<AnyObject>> = msg_send![web, window];
        let window = window?;
        let name = window.class().name().to_string_lossy();
        is_fullscreen_window_class(&name).then_some(window)
    }
}

static OWNER: u8 = 0;

fn attach(
    controller: &AnyObject,
    key: *const c_void,
    view: &AnyObject,
    policy: objc2::ffi::objc_AssociationPolicy,
) {
    unsafe {
        objc2::ffi::objc_setAssociatedObject(
            std::ptr::from_ref(controller).cast_mut(),
            key,
            std::ptr::from_ref(view).cast_mut(),
            policy,
        );
    }
}

pub(super) fn own_controller(controller: &AnyObject, view: &AnyObject) {
    let key = std::ptr::addr_of!(OWNER).cast();
    attach(controller, key, view, objc2::ffi::OBJC_ASSOCIATION_ASSIGN);
}

pub(super) fn outlive_controller(controller: &AnyObject, view: &AnyObject) {
    let owner = unsafe {
        objc2::ffi::objc_getAssociatedObject(controller, std::ptr::addr_of!(OWNER).cast())
    };
    if owner.is_null() || std::ptr::eq(owner, view) {
        let key = std::ptr::from_ref(view).cast();
        attach(
            controller,
            key,
            view,
            objc2::ffi::OBJC_ASSOCIATION_RETAIN_NONATOMIC,
        );
    }
}

fn controller_of(window: &AnyObject) -> Option<Retained<AnyObject>> {
    unsafe { msg_send![window, windowController] }
}

pub(super) fn note_fullscreen_controller(web: &WKWebView) {
    if let Some(controller) = fullscreen_window_of(web).and_then(|window| controller_of(&window)) {
        own_controller(&controller, web);
    }
}

pub(super) fn outlive_fullscreen_controllers(web: &WKWebView) {
    let windows: Retained<NSArray<AnyObject>> = unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        msg_send![&*app, windows]
    };
    windows
        .iter()
        .filter(|window| is_fullscreen_window_class(&window.class().name().to_string_lossy()))
        .filter_map(|window| controller_of(&window))
        .for_each(|controller| outlive_controller(&controller, web));
}

pub(super) fn exit_fullscreen_view(web: &WKWebView) -> bool {
    match fullscreen_state(web) {
        FullscreenState::NotInFullscreen => return false,
        FullscreenState::Exiting => return true,
        FullscreenState::Entering | FullscreenState::InFullscreen => {}
    }
    if let Some(controller) = fullscreen_window_of(web).and_then(|window| controller_of(&window)) {
        let can_exit: bool =
            unsafe { msg_send![&*controller, respondsToSelector: sel!(requestExitFullScreen)] };
        if can_exit {
            unsafe {
                let _: () = msg_send![&*controller, requestExitFullScreen];
            }
            return true;
        }
    }
    let script = NSString::from_str(
        "if (document.fullscreenElement) document.exitFullscreen(); else if (document.webkitFullscreenElement) document.webkitExitFullscreen();",
    );
    unsafe {
        web.evaluateJavaScript_completionHandler(&script, None);
    }
    true
}

pub fn is_in_fullscreen(tab: &TabId) -> bool {
    with_page(tab, |page| fullscreen_state_of(&page.web) != 0).unwrap_or(false)
        || RETIRING_FULLSCREEN.with(|pages| {
            pages.borrow().values().any(|(retiring_tab, page)| {
                retiring_tab.as_ref() == Some(tab) && fullscreen_state_of(&page.web) != 0
            })
        })
}

pub fn is_held_in_fullscreen(tab: &TabId) -> bool {
    with_page(tab, |page| fullscreen_window_of(&page.web).is_some()).unwrap_or(false)
}

pub fn view_has_fullscreen_window(view: NativeViewHandle) -> bool {
    let Some(web) = (unsafe { view.0.cast::<WKWebView>().as_ref() }) else {
        return false;
    };
    fullscreen_window_of(web).is_some()
}

pub fn exit_fullscreen(tab: &TabId) -> bool {
    let active = with_page(tab, |page| {
        (fullscreen_state_of(&page.web) != 0).then(|| page.web.clone())
    })
    .flatten();
    let parked: Vec<Retained<WKWebView>> = RETIRING_FULLSCREEN.with(|pages| {
        pages
            .borrow()
            .values()
            .filter(|(retiring_tab, page)| {
                retiring_tab.as_ref() == Some(tab) && fullscreen_state_of(&page.web) != 0
            })
            .map(|(_, page)| page.web.clone())
            .collect()
    });
    let mut exited = false;
    for web in active.into_iter().chain(parked) {
        if exit_fullscreen_view(&web) {
            exited = true;
        }
    }
    exited
}

pub fn when_fullscreen_exits(tab: &TabId, then: impl FnOnce() + Send + 'static) -> bool {
    let delegate = with_page(tab, |page| {
        (fullscreen_state_of(&page.web) != 0).then(|| page.delegate.clone())
    })
    .flatten()
    .or_else(|| {
        RETIRING_FULLSCREEN.with(|pages| {
            pages
                .borrow()
                .values()
                .find(|(retiring_tab, page)| {
                    retiring_tab.as_ref() == Some(tab) && fullscreen_state_of(&page.web) != 0
                })
                .map(|(_, page)| page.delegate.clone())
        })
    });
    let Some(delegate) = delegate else {
        return false;
    };
    delegate
        .ivars()
        .fullscreen_exit_waiters
        .borrow_mut()
        .push(Box::new(then));
    true
}

fn fullscreen_focus_allowed(
    state: isize,
    key: Option<usize>,
    fullscreen: usize,
    owner: Option<usize>,
    pip: Option<usize>,
) -> bool {
    state == objc2_web_kit::WKFullscreenState::InFullscreen.0
        && key.is_none_or(|key| {
            key != fullscreen && (Some(key) == pip || owner.is_none_or(|owner| key == owner))
        })
}

#[cfg(test)]
#[test]
fn held_fullscreen_can_take_focus_from_only_its_owner_or_video_pip() {
    let full = objc2_web_kit::WKFullscreenState::InFullscreen.0;
    for state in [0, 1, 3] {
        assert!(!fullscreen_focus_allowed(
            state,
            Some(3),
            1,
            Some(2),
            Some(3)
        ));
    }
    assert!(fullscreen_focus_allowed(full, None, 1, Some(2), None));
    assert!(fullscreen_focus_allowed(full, Some(2), 1, Some(2), None));
    assert!(fullscreen_focus_allowed(full, Some(3), 1, Some(2), Some(3)));
    assert!(!fullscreen_focus_allowed(full, Some(3), 1, Some(2), None));
    assert!(!fullscreen_focus_allowed(
        full,
        Some(4),
        1,
        Some(2),
        Some(3)
    ));
    assert!(!fullscreen_focus_allowed(
        full,
        Some(1),
        1,
        Some(2),
        Some(3)
    ));
}

pub fn focus_fullscreen_window(
    tab: &TabId,
    owner_window: Option<ardia_engine::NativeWindowHandle>,
    pip_key_window: Option<usize>,
) -> bool {
    if background() {
        return false;
    }
    with_page(tab, |page| {
        let state = fullscreen_state_of(&page.web);
        let Some(fs_window) = fullscreen_window_of(&page.web) else {
            return false;
        };
        unsafe {
            let app: *mut AnyObject = msg_send![objc2::class!(NSApplication), sharedApplication];
            if app.is_null() {
                return false;
            }
            let active: bool = msg_send![app, isActive];
            if !active {
                return false;
            }
            let key: *mut AnyObject = msg_send![app, keyWindow];
            if !fullscreen_focus_allowed(
                state,
                (!key.is_null()).then_some(key as usize),
                Retained::as_ptr(&fs_window) as usize,
                owner_window.map(|owner| owner.0 as usize),
                pip_key_window,
            ) {
                return false;
            }
            ardia_engine::macos::platform::show_in_front_with_keyboard(
                ardia_engine::NativeWindowHandle(std::ptr::from_ref(&*fs_window).cast_mut().cast()),
            );
            ardia_telemetry::counts::count("webkit_fullscreen_focus_restored_on_activate");
            true
        }
    })
    .unwrap_or(false)
}

const FULLSCREEN_RETIRE_TIMEOUT_SECS: f64 = 2.5;

thread_local! {
    static RETIRING_FULLSCREEN: RefCell<HashMap<u64, (Option<TabId>, Page)>> =
        RefCell::new(HashMap::new());
    static NEXT_RETIRING_FULLSCREEN: Cell<u64> = const { Cell::new(0) };
}

impl PageDelegate {
    fn track_fullscreen_retire<R>(&self, step: impl FnOnce(&mut FullscreenRetire) -> R) -> R {
        let mut retire = self.ivars().retiring_fullscreen.get();
        let result = step(&mut retire);
        self.ivars().retiring_fullscreen.set(retire);
        result
    }

    fn unwatch_except_fullscreen(&self, web: &WKWebView) {
        let mut kept = Vec::new();
        for key in self.ivars().watching.take() {
            if key == FULLSCREEN_STATE {
                kept.push(key);
                continue;
            }
            unsafe {
                let _: () = msg_send![
                    web,
                    removeObserver: self,
                    forKeyPath: &*NSString::from_str(key)
                ];
            }
        }
        *self.ivars().watching.borrow_mut() = kept;
    }
}

pub(super) fn complete_retire(tab: Option<TabId>, page: Page) {
    let state = fullscreen_state(&page.web);
    let action = page
        .delegate
        .track_fullscreen_retire(|retire| retire.begin(state, false));
    match action {
        RetireAction::TeardownNow | RetireAction::None | RetireAction::ScheduleTeardown => {
            finish_retire(page);
        }
        RetireAction::RequestExitAndHold | RetireAction::Hold => {
            page.delegate.unwatch_except_fullscreen(&page.web);
            let exit_web = (action == RetireAction::RequestExitAndHold).then(|| page.web.clone());
            park_retiring_fullscreen(tab, page);
            if let Some(web) = exit_web {
                exit_fullscreen_view(&web);
            }
        }
    }
}

pub(super) fn drain_retiring_fullscreen_on_exit() {
    let parked: Vec<Page> = RETIRING_FULLSCREEN
        .try_with(|pages| {
            std::mem::take(&mut *pages.borrow_mut())
                .into_values()
                .map(|(_, page)| page)
                .collect()
        })
        .unwrap_or_default();
    for page in parked {
        let state = fullscreen_state(&page.web);
        let _ = page
            .delegate
            .track_fullscreen_retire(|retire| retire.begin(state, true));
        finish_retire(page);
    }
}

fn finish_retire(page: Page) {
    cancel_retire_selector(&page.delegate, sel!(ardiaFullscreenRetireTimeout));
    cancel_retire_selector(&page.delegate, sel!(ardiaFinishFullscreenRetire));
    page.delegate.ivars().retiring_fullscreen_id.set(0);
    page.delegate.unwatch(&page.web);
    end_page(&page.web);
    page.web.removeFromSuperview();
    for waiter in page.delegate.ivars().fullscreen_exit_waiters.take() {
        waiter();
    }
}

fn park_retiring_fullscreen(tab: Option<TabId>, page: Page) {
    let id = NEXT_RETIRING_FULLSCREEN.with(|next| {
        let id = next.get().wrapping_add(1).max(1);
        next.set(id);
        id
    });
    page.delegate.ivars().retiring_fullscreen_id.set(id);
    let delegate = page.delegate.clone();
    RETIRING_FULLSCREEN.with(|pages| {
        pages.borrow_mut().insert(id, (tab, page));
    });
    schedule_fullscreen_retire_timeout(&delegate);
}

fn take_retiring_fullscreen(delegate: &PageDelegate) -> Option<Page> {
    let id = delegate.ivars().retiring_fullscreen_id.replace(0);
    if id == 0 {
        return None;
    }
    RETIRING_FULLSCREEN.with(|pages| pages.borrow_mut().remove(&id).map(|(_, page)| page))
}

fn cancel_retire_selector(delegate: &PageDelegate, selector: Sel) {
    unsafe {
        let _: () = msg_send![
            objc2::class!(NSObject),
            cancelPreviousPerformRequestsWithTarget: delegate,
            selector: selector,
            object: None::<&AnyObject>
        ];
    }
}

fn schedule_fullscreen_retire_timeout(delegate: &PageDelegate) {
    cancel_retire_selector(delegate, sel!(ardiaFullscreenRetireTimeout));
    unsafe {
        let _: () = msg_send![
            delegate,
            performSelector: sel!(ardiaFullscreenRetireTimeout),
            withObject: None::<&AnyObject>,
            afterDelay: FULLSCREEN_RETIRE_TIMEOUT_SECS
        ];
    }
}

fn schedule_fullscreen_retire_finish(delegate: &PageDelegate) {
    unsafe {
        let _: () = msg_send![
            delegate,
            performSelectorOnMainThread: sel!(ardiaFinishFullscreenRetire),
            withObject: None::<&AnyObject>,
            waitUntilDone: false
        ];
    }
}

pub(super) fn fullscreen_retire_state_changed(
    delegate: &PageDelegate,
    web: &WKWebView,
    raw_state: isize,
) {
    let state = FullscreenState::from_raw(raw_state);
    match delegate.track_fullscreen_retire(|retire| retire.on_state_change(state)) {
        RetireAction::RequestExitAndHold => {
            exit_fullscreen_view(web);
            schedule_fullscreen_retire_timeout(delegate);
        }
        RetireAction::ScheduleTeardown => {
            schedule_fullscreen_retire_finish(delegate);
        }
        RetireAction::Hold | RetireAction::None | RetireAction::TeardownNow => {}
    }
}

fn advance_fullscreen_retire(
    delegate: &PageDelegate,
    step: impl FnOnce(&mut FullscreenRetire, FullscreenState) -> RetireAction,
) {
    let Some(web) = delegate.web() else {
        let _ = take_retiring_fullscreen(delegate);
        return;
    };
    let state = fullscreen_state(&web);
    match delegate.track_fullscreen_retire(|retire| step(retire, state)) {
        RetireAction::TeardownNow => {
            if let Some(page) = take_retiring_fullscreen(delegate) {
                finish_retire(page);
            }
        }
        RetireAction::RequestExitAndHold => {
            exit_fullscreen_view(&web);
            schedule_fullscreen_retire_timeout(delegate);
        }
        RetireAction::Hold => {
            schedule_fullscreen_retire_timeout(delegate);
        }
        RetireAction::None | RetireAction::ScheduleTeardown => {}
    }
}

pub(super) fn run_scheduled_fullscreen_retire(delegate: &PageDelegate) {
    advance_fullscreen_retire(delegate, FullscreenRetire::on_scheduled_teardown);
}

pub(super) fn run_fullscreen_retire_timeout(delegate: &PageDelegate) {
    advance_fullscreen_retire(delegate, FullscreenRetire::on_timeout);
}
