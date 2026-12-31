use std::rc::Rc;

use super::*;
use crate::page::store_exit::StoreExit;

thread_local! {
    static STORE_EXIT: Rc<StoreExit> = Rc::default();
}

mod removal;
pub use removal::*;

pub(super) fn stored_override(profile: &str, host: &str) -> Option<f64> {
    ZOOMS.with(|z| {
        z.borrow()
            .get(&(profile.to_owned(), host.to_owned()))
            .copied()
    })
}

pub(super) fn stored_zoom(profile: &str, host: &str) -> f64 {
    stored_override(profile, host).unwrap_or_else(default_zoom)
}

impl Page {
    pub(super) fn committed_zoom_host(&self) -> Option<String> {
        self.delegate
            .ivars()
            .committed_origin
            .borrow()
            .as_deref()
            .map(host_of)
    }
}

pub(super) fn store_zoom(profile: &str, host: &str, zoom: f64) {
    if host.is_empty() || !zoom.is_finite() || zoom <= 0.0 {
        return;
    }
    ZOOMS.with(|z| {
        let mut z = z.borrow_mut();
        let key = (profile.to_owned(), host.to_owned());
        if (zoom - default_zoom()).abs() < 0.001 {
            z.remove(&key);
        } else {
            z.insert(key, zoom);
        }
    });
    PAGES.with_borrow(|pages| {
        for page in pages.values() {
            if page.delegate.ivars().profile.borrow().as_str() == profile
                && page.committed_zoom_host().as_deref() == Some(host)
                && (unsafe { page.web.pageZoom() } - zoom).abs() > 0.001
            {
                unsafe { page.web.setPageZoom(zoom) };
                page.delegate.emit(WebKitEvent::Zoom(zoom));
            }
        }
    });
}

fn scope() -> String {
    let cwd = std::env::current_dir().unwrap_or_default();
    let plain = normalized_scope(std::env::var("ARDIA_DATA_DIR").ok().as_deref(), &cwd);
    if plain.is_empty() {
        return plain;
    }
    let standardized: Retained<NSString> =
        unsafe { msg_send![&*NSString::from_str(&plain), stringByStandardizingPath] };
    standardized.to_string()
}

fn store_uuid(profile: &str) -> Option<Retained<NSUUID>> {
    let text = uuid_string(&store_identifier(&scope(), profile));
    NSUUID::initWithUUIDString(NSUUID::alloc(), &NSString::from_str(&text))
}

pub(super) fn data_store(
    mtm: MainThreadMarker,
    profile: &str,
    private: bool,
) -> Retained<WKWebsiteDataStore> {
    if private {
        let base = private_base(profile).to_owned();
        return PRIVATE.with(|p| {
            p.borrow_mut()
                .entry(base)
                .or_insert_with(|| unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) })
                .clone()
        });
    }
    STORES.with(|s| {
        s.borrow_mut()
            .entry(profile.to_owned())
            .or_insert_with(|| {
                let store = match store_uuid(profile) {
                    Some(uuid) => unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid, mtm) },
                    None => unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) },
                };
                crate::notification_workers::attach_workers(&store, profile);
                store
            })
            .clone()
    })
}

fn safari() -> String {
    SAFARI.with(|cell| {
        cell.borrow_mut()
            .get_or_insert_with(|| {
                let paths = [
                    "/Applications/Safari.app",
                    "/System/Volumes/Preboot/Cryptexes/App/System/Applications/Safari.app",
                ];
                let found = paths.iter().find_map(|path| unsafe {
                    let bundle: Option<Retained<AnyObject>> = msg_send![
                        objc2::class!(NSBundle),
                        bundleWithPath: &*NSString::from_str(path)
                    ];
                    let bundle = bundle?;
                    let info: Option<Retained<AnyObject>> = msg_send![&*bundle, infoDictionary];
                    let info = info?;
                    let value: Option<Retained<NSString>> = msg_send![
                        &*info,
                        objectForKey: &*NSString::from_str("CFBundleShortVersionString")
                    ];
                    value.map(|v| v.to_string())
                });
                safari_version(found.as_deref())
            })
            .clone()
    })
}

pub(super) fn base_preferences(preferences: &WKPreferences) {
    unsafe {
        preferences.setElementFullscreenEnabled(!background());
        preferences.setJavaScriptCanOpenWindowsAutomatically(true);
        preferences.setFraudulentWebsiteWarningEnabled(
            FRAUD_WARNINGS.load(std::sync::atomic::Ordering::Relaxed),
        );
        let pip: bool = msg_send![preferences, respondsToSelector: sel!(_setAllowsPictureInPictureMediaPlayback:)];
        if pip {
            let _: () = msg_send![preferences, _setAllowsPictureInPictureMediaPlayback: true];
        }
    }
    decode_protected_video_in_webkit(preferences);
}

fn decode_protected_video_in_webkit(preferences: &WKPreferences) {
    unsafe {
        let listed: bool = msg_send![WKPreferences::class(), respondsToSelector: sel!(_features)];
        let settable: bool =
            msg_send![preferences, respondsToSelector: sel!(_setEnabled:forFeature:)];
        if !listed || !settable {
            return;
        }
        let name = NSString::from_str("VideoRendererUseDecompressionSessionForProtected");
        let features: Retained<NSArray<AnyObject>> = msg_send![WKPreferences::class(), _features];
        for feature in features.iter() {
            let key: Retained<NSString> = msg_send![&*feature, key];
            if key.isEqualToString(&name) {
                let _: () = msg_send![preferences, _setEnabled: true, forFeature: &*feature];
            }
        }
    }
}

fn bridge(mtm: MainThreadMarker) -> Retained<Bridge> {
    BRIDGE.with(|b| {
        b.borrow_mut()
            .get_or_insert_with(|| Bridge::create(mtm))
            .clone()
    })
}

pub(super) fn configuration(
    mtm: MainThreadMarker,
    profile: &str,
    private: bool,
) -> Retained<WKWebViewConfiguration> {
    unsafe {
        let config = WKWebViewConfiguration::new(mtm);
        config.setWebsiteDataStore(&data_store(mtm, profile, private));
        let controller = WKUserContentController::new(mtm);
        let world = WKContentWorld::worldWithName(&NSString::from_str("ardia"), mtm);
        let page = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &NSString::from_str(PAGE_SCRIPT),
            WKUserScriptInjectionTime::AtDocumentEnd,
            true,
            &world,
        );
        controller.addUserScript(&page);
        let passkeys = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
            WKUserScript::alloc(mtm),
            &NSString::from_str(HIDE_PASSKEYS),
            WKUserScriptInjectionTime::AtDocumentStart,
            false,
            &WKContentWorld::pageWorld(mtm),
        );
        if !crate::passkeys::entitled() {
            controller.addUserScript(&passkeys);
        }
        controller.addScriptMessageHandler_contentWorld_name(
            ProtocolObject::from_ref(&*bridge(mtm)),
            &world,
            &NSString::from_str("ardia"),
        );
        crate::content_rules::attach(&controller);
        crate::plugin_scripts::attach(&controller, private);
        crate::services::install(&controller);
        config.setUserContentController(&controller);
        config.setApplicationNameForUserAgent(Some(&NSString::from_str(&application_name(
            &safari(),
        ))));
        config.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::None);
        config.setAllowsAirPlayForMediaPlayback(true);
        base_preferences(&config.preferences());
        config.setUpgradeKnownHostsToHTTPS(true);
        config
            .defaultWebpagePreferences()
            .setPreferredContentMode(WKContentMode::Desktop);
        config
    }
}

pub(super) fn prepare(web: &WKWebView, delegate: &PageDelegate, inspectable: bool) {
    unsafe {
        web.setNavigationDelegate(Some(ProtocolObject::from_ref(delegate)));
        web.setUIDelegate(Some(ProtocolObject::from_ref(delegate)));
        web.setAllowsBackForwardNavigationGestures(true);
        web.setAllowsMagnification(true);
        web.setInspectable(inspectable);
        if background() {
            if responds(web, sel!(_setWindowOcclusionDetectionEnabled:)) {
                let _: () = msg_send![web, _setWindowOcclusionDetectionEnabled: false];
            }
            apply_mute(web, true);
        }
    }
    delegate.watch(web);
    crate::plugin_scripts::attach_view(web);
    stamp_history(delegate);
}

pub(super) fn apply_mute(web: &WKWebView, on: bool) {
    if !responds(web, sel!(_setPageMuted:)) || !responds(web, sel!(_mediaMutedState)) {
        return;
    }
    let silenced = on || background();
    unsafe {
        let current: usize = msg_send![web, _mediaMutedState];
        let next = if silenced { current | 1 } else { current & !1 };
        if next != current {
            let _: () = msg_send![web, _setPageMuted: next];
        }
    }
}

pub fn end_private_session(base_profile: &str) {
    let base = private_base(base_profile);
    let ended = PRIVATE.with(|p| p.borrow_mut().remove(base));
    let session = private_lists::session(base);
    private_lists::clear(base, None);
    crate::certs::forget_store(&session);
    crate::content_rules::forget_strict_passes(&session);
    crate::downloads::release_private_hosts(base);
    if let Some(store) = ended {
        remove_store_data(&store, &all_data_types(), None, Box::new(|| {}));
    }
}

fn all_data_types() -> Vec<String> {
    let mut types = Vec::new();
    unsafe {
        let set: Retained<AnyObject> =
            msg_send![objc2::class!(WKWebsiteDataStore), allWebsiteDataTypes];
        let list: Retained<objc2_foundation::NSArray<NSString>> = msg_send![&*set, allObjects];
        for kind in list.iter() {
            types.push(kind.to_string());
        }
    }
    types
}

fn remove_store_data(
    store: &WKWebsiteDataStore,
    types: &[String],
    since_ms: Option<f64>,
    done: Box<dyn FnOnce()>,
) {
    if types.is_empty() {
        return done();
    }
    let names: Vec<Retained<NSString>> = types.iter().map(|t| NSString::from_str(t)).collect();
    let refs: Vec<&NSString> = names.iter().map(|n| &**n).collect();
    let array = objc2_foundation::NSArray::from_slice(&refs);
    let slot = Cell::new(Some(done));
    let carried = crate::counted::carried();
    let finished = RcBlock::new(move || {
        let _counting = carried.enter();
        if let Some(done) = slot.take() {
            done();
        }
    });
    unsafe {
        let set: Retained<AnyObject> = msg_send![objc2::class!(NSSet), setWithArray: &*array];
        let since: Retained<AnyObject> = match since_ms {
            Some(ms) => msg_send![
                objc2::class!(NSDate),
                dateWithTimeIntervalSince1970: ms / 1000.0
            ],
            None => msg_send![objc2::class!(NSDate), distantPast],
        };
        let _: () = msg_send![
            store,
            removeDataOfTypes: &*set,
            modifiedSince: &*since,
            completionHandler: &*finished
        ];
    }
}

struct ClearJoin {
    left: usize,
    ok: bool,
    done: Option<Box<dyn FnOnce(bool) + Send>>,
}

type SharedClear = std::sync::Arc<std::sync::Mutex<ClearJoin>>;

fn clear_part(join: &SharedClear) -> Box<dyn FnOnce(bool) + Send> {
    if let Ok(mut join) = join.lock() {
        join.left += 1;
    }
    let join = std::sync::Arc::clone(join);
    Box::new(move |ok| settle_clear_part(&join, ok))
}

fn settle_clear_part(join: &SharedClear, ok: bool) {
    let finished = {
        let Ok(mut join) = join.lock() else {
            return;
        };
        join.ok &= ok;
        join.left = join.left.saturating_sub(1);
        if join.left == 0 {
            join.done.take().map(|done| (done, join.ok))
        } else {
            None
        }
    };
    if let Some((done, ok)) = finished {
        done(ok);
    }
}

pub fn clear_browsing_data(
    profile: &str,
    history: bool,
    site_data: bool,
    cache: bool,
    since_ms: Option<f64>,
    done: Box<dyn FnOnce(bool) + Send>,
) {
    let join: SharedClear = std::sync::Arc::new(std::sync::Mutex::new(ClearJoin {
        left: 1,
        ok: true,
        done: Some(done),
    }));
    let since_ms = since_ms.filter(|ms| ms.is_finite() && *ms > 0.0);
    let private = profile.contains('@');
    if history {
        private_lists::clear(profile, since_ms);
    }
    if history && !private {
        clear_history(profile, since_ms, clear_part(&join));
    }
    if site_data && !private {
        crate::certs::forget_transport(profile, since_ms.map(|ms| ms / 1000.0), clear_part(&join));
    }
    let types = clear_types(&all_data_types(), site_data, cache);
    let store = if private {
        PRIVATE.with(|p| p.borrow().get(private_base(profile)).cloned())
    } else {
        STORES
            .with(|s| s.borrow().get(profile).cloned())
            .or_else(|| store_for(profile, false))
    };
    if let Some(store) = store.filter(|_| !types.is_empty()) {
        let part = clear_part(&join);
        remove_store_data(&store, &types, since_ms, Box::new(move || part(true)));
    }
    settle_clear_part(&join, true);
}

pub fn store_for(profile: &str, private: bool) -> Option<Retained<WKWebsiteDataStore>> {
    if pump_closed() {
        return None;
    }
    MainThreadMarker::new().map(|mtm| data_store(mtm, profile, private))
}

#[cfg(any(test, feature = "test-hooks"))]
pub fn pending_store_replies_for_test() -> usize {
    STORE_EXIT.with(|exit| exit.pending())
}

pub fn prepare_for_exit(ready: impl FnOnce() + 'static) {
    if MainThreadMarker::new().is_none() {
        stop_main_pump();
        ready();
        return;
    }
    let exit = STORE_EXIT.with(Rc::clone);
    if !exit.begin(ready) {
        return;
    }
    stop_main_pump();
    crate::site_data::native::close_all();
    crate::downloads::release_resume_hosts();
    drop(PRIVATE.take());
    let stores = STORES.take();
    exit.wait_for(stores.len());
    for store in stores.into_values() {
        let supported: bool = unsafe {
            msg_send![&*store, respondsToSelector: sel!(_setCompletionHandlerForRemovalFromNetworkProcess:)]
        };
        if !supported {
            continue;
        }
        let finished = exit.clone().reply();
        let carried = crate::counted::carried();
        let reply = RcBlock::new(move |error: *mut NSError| {
            let _counting = carried.enter();
            if !error.is_null() {
                log::warn!("WebKit could not confirm the store closed at quit");
            }
            finished();
        });
        unsafe {
            let _: () =
                msg_send![&*store, _setCompletionHandlerForRemovalFromNetworkProcess: &*reply];
        }
    }
}

pub fn set_host_zoom(profile: &str, host: &str, zoom: f64) {
    store_zoom(profile, host, zoom);
}
