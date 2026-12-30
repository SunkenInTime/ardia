use super::*;

pub fn prepare_sleep(tab: &TabId, destination: &str) -> bool {
    let Some(delegate) = delegate_of(tab) else {
        return false;
    };
    if delegate.ivars().first_load.waiting() || destination.is_empty() {
        return false;
    }
    let kept = if known_safety(&delegate, |s| s.private).unwrap_or(true) {
        private_lists::keep_as_it_closes(&delegate, Some(destination))
    } else {
        history_snapshot(&delegate).is_some_and(|save| {
            save.body["url"]
                .as_str()
                .is_some_and(|url| text::same_page(url, destination))
                && save.fits()
                && saved_lists::queue_save(save)
        })
    };
    if kept {
        cancel_history_save(&delegate);
        with_safety(&delegate, |s| s.history_generation = None);
    }
    kept
}

pub(super) fn let_go_of_tab(delegate: &PageDelegate) {
    cancel_history_save(delegate);
    form_state::save_on_close(delegate);
    private_lists::keep_as_it_closes(delegate, None);
    let tab = delegate.ivars().tab.take();
    if let Some(tab) = tab {
        crate::page_events::forget_security(&tab);
        drop_capture_requests(&tab);
    }
}

pub(super) fn capturing(web: &WKWebView) -> bool {
    unsafe {
        let camera: isize = if responds(web, sel!(cameraCaptureState)) {
            msg_send![web, cameraCaptureState]
        } else {
            0
        };
        let microphone: isize = if responds(web, sel!(microphoneCaptureState)) {
            msg_send![web, microphoneCaptureState]
        } else {
            0
        };
        let display: isize = if responds(web, sel!(_displayCaptureState)) {
            msg_send![web, _displayCaptureState]
        } else {
            0
        };
        camera != 0 || microphone != 0 || display != 0
    }
}

pub(super) fn quiet(web: &WKWebView) {
    if capturing(web) {
        telemetry::counts::count("webkit_captures_stopped_on_close");
    }
    unsafe {
        web.setUIDelegate(None);
        web.pauseAllMediaPlaybackWithCompletionHandler(None);
        let none = std::ptr::null::<AnyObject>();
        if responds(web, sel!(_stopMediaCapture)) {
            let _: () = msg_send![web, _stopMediaCapture];
        } else {
            if responds(web, sel!(setCameraCaptureState:completionHandler:)) {
                let _: () = msg_send![web, setCameraCaptureState: 0isize, completionHandler: none];
            }
            if responds(web, sel!(setMicrophoneCaptureState:completionHandler:)) {
                let _: () =
                    msg_send![web, setMicrophoneCaptureState: 0isize, completionHandler: none];
            }
        }
    }
}

pub fn leave(tab: &TabId) -> Option<u64> {
    let page = PAGES.with(|pages| pages.borrow_mut().remove(tab))?;
    retire_dialogs(&page.delegate);
    forget_external_asks_for_delegate(&page.delegate);
    let_go_of_tab(&page.delegate);
    quiet(&page.web);
    *page.delegate.ivars().sink.borrow_mut() = None;
    let left = NEXT_LEFT.with(|next| next.replace(next.get() + 1));
    LEFT.with(|pages| pages.borrow_mut().insert(left, page));
    Some(left)
}

pub fn close_left(left: u64) {
    if let Some(page) = LEFT.with(|pages| pages.borrow_mut().remove(&left)) {
        retire(page);
    }
}
