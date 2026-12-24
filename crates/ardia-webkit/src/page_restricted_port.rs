use crate::restricted_port::{BlockPage, PendingBlockPages};

fn note_block_page(
    delegate: &PageDelegate,
    shown: Option<Retained<WKNavigation>>,
    url: &str,
    kind: BlockPage,
) {
    if let Some(navigation) = shown {
        with_safety(delegate, |s| {
            s.pending_block_pages.sent(navigation, url, kind)
        });
    }
}

fn main_frame_navigation(action: &WKNavigationAction) -> Option<*const WKNavigation> {
    let navigation: Option<*const WKNavigation> =
        if action.respondsToSelector(sel!(mainFrameNavigation)) {
            Some(unsafe { msg_send![action, mainFrameNavigation] })
        } else if action.respondsToSelector(sel!(_mainFrameNavigation)) {
            Some(unsafe { msg_send![action, _mainFrameNavigation] })
        } else {
            None
        };
    navigation.filter(|navigation| !navigation.is_null())
}

fn block_page_loading(delegate: &PageDelegate, action: &WKNavigationAction, url: &str) -> bool {
    if known_safety(delegate, |s| s.pending_block_pages.is_empty()).unwrap_or(true) {
        return false;
    }
    let navigation = main_frame_navigation(action);
    with_safety(delegate, |s| s.pending_block_pages.allows(navigation, url))
}

fn restricted_port_policy(
    delegate: &PageDelegate,
    web: &WKWebView,
    action: &WKNavigationAction,
    url: &str,
) -> Option<WKNavigationActionPolicy> {
    if !crate::restricted_port::is_restricted_port(url) {
        return None;
    }
    if block_page_loading(delegate, action, url) {
        return Some(WKNavigationActionPolicy::Allow);
    }
    let shown = show_error_page(
        delegate,
        web,
        crate::restricted_port::WEBKIT_ERROR_DOMAIN,
        crate::restricted_port::RESTRICTED_PORT,
        url,
    );
    note_block_page(delegate, shown, url, BlockPage::RestrictedPort);
    delegate.queue_navigation();
    Some(WKNavigationActionPolicy::Cancel)
}
