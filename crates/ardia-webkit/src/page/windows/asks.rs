use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use ardia_state::TabId;
use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{LaunchingExternalUriSchemeEventHandler, PermissionRequestedEventHandler};
use windows::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCSTR, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface as _, PCWSTR, PWSTR, w};

use super::{Page, WebKitEvent, flag, text};
use crate::page_events::PageEvent;
use crate::page_text::{ExternalApp, external_app_request};

type Grant = (String, String, String);

struct Outside {
    tab: TabId,
    url: String,
    grant: Option<Grant>,
}

thread_local! {
    static OUTSIDE: RefCell<HashMap<String, Outside>> = RefCell::default();
    static GRANTS: RefCell<HashSet<Grant>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

pub(super) unsafe fn listen(page: &Rc<Page>, web: &ICoreWebView2) -> windows::core::Result<()> {
    let mut token = 0i64;
    unsafe {
        let me = Rc::downgrade(page);
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                match (me.upgrade(), args) {
                    (Some(page), Some(args)) => page.permission_asked(&args),
                    _ => Ok(()),
                }
            })),
            &mut token,
        )?;
        let me = Rc::downgrade(page);
        web.cast::<ICoreWebView2_18>()?
            .add_LaunchingExternalUriScheme(
                &LaunchingExternalUriSchemeEventHandler::create(Box::new(move |_, args| {
                    match (me.upgrade(), args) {
                        (Some(page), Some(args)) => page.other_app_asked(&args),
                        _ => Ok(()),
                    }
                })),
                &mut token,
            )
    }
}

fn kind_name(kind: COREWEBVIEW2_PERMISSION_KIND) -> Option<&'static str> {
    Some(match kind {
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => "camera",
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "microphone",
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "location",
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => "notifications",
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => "clipboard",
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES => "midi",
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => "multipleDownloads",
        COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS
        | COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT
        | COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE => "other",
        _ => return None,
    })
}

fn handler_of(scheme: &str, wanted: ASSOCSTR) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    let found = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            wanted,
            &HSTRING::from(scheme),
            PCWSTR::null(),
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        )
    };
    if found.is_err() {
        return None;
    }
    let end = buffer.iter().position(|unit| *unit == 0)?;
    Some(String::from_utf16_lossy(&buffer[..end])).filter(|name| !name.is_empty())
}

fn open_outside(url: &str) {
    if std::env::var_os("ARDIA_BACKGROUND").is_some_and(|on| !on.is_empty() && on != "0") {
        log::info!("a link to another app isn't opened from a background instance");
        return;
    }
    let _ = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
}

impl Page {
    fn permission_asked(
        &self,
        args: &ICoreWebView2PermissionRequestedEventArgs,
    ) -> windows::core::Result<()> {
        let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
        unsafe { args.PermissionKind(&mut kind) }?;
        let url = text(|out| unsafe { args.Uri(out) });
        let origin = crate::site_settings::origin_of(&url);
        let tab = self.tab.borrow().clone();
        let (Some(kind), Some(origin), Some(tab)) = (kind_name(kind), origin, tab) else {
            return Ok(());
        };
        if let Ok(args) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
            unsafe { args.SetSavesInProfile(false) }?;
        }
        if let Ok(args) = args.cast::<ICoreWebView2PermissionRequestedEventArgs2>() {
            unsafe { args.SetHandled(true) }?;
        }
        if kind == "clipboard"
            && let "allow" | "block" = crate::site_settings::policy(&self.profile, &origin)
                .clipboard
                .as_str()
        {
            let allowed = crate::site_settings::policy(&self.profile, &origin).clipboard == "allow";
            return unsafe {
                args.SetState(if allowed {
                    COREWEBVIEW2_PERMISSION_STATE_ALLOW
                } else {
                    COREWEBVIEW2_PERMISSION_STATE_DENY
                })
            };
        }
        let later = unsafe { args.GetDeferral() }?;
        let args = args.clone();
        crate::permissions::request(
            &tab,
            &self.profile,
            &origin,
            vec![kind.to_owned()],
            Box::new(move |allowed| unsafe {
                let _ = args.SetState(if allowed {
                    COREWEBVIEW2_PERMISSION_STATE_ALLOW
                } else {
                    COREWEBVIEW2_PERMISSION_STATE_DENY
                });
                let _ = later.Complete();
            }),
        );
        Ok(())
    }

    fn other_app_asked(
        &self,
        args: &ICoreWebView2LaunchingExternalUriSchemeEventArgs,
    ) -> windows::core::Result<()> {
        unsafe { args.SetCancel(true) }?;
        let url = text(|out| unsafe { args.Uri(out) });
        let origin = text(|out| unsafe { args.InitiatingOrigin(out) });
        let origin = crate::site_settings::origin_of(&origin);
        let Some(tab) = self.tab.borrow().clone() else {
            return Ok(());
        };
        let scheme = url
            .split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase())
            .unwrap_or_default();
        if scheme.is_empty() || !flag(|out| unsafe { args.IsUserInitiated(out) }) && !self.shown() {
            return Ok(());
        }
        let app = handler_of(&scheme, ASSOCSTR_FRIENDLYAPPNAME);
        let path = handler_of(&scheme, ASSOCSTR_EXECUTABLE);
        let grant = origin
            .clone()
            .filter(|_| app.is_some())
            .map(|origin| (self.profile.clone(), origin, scheme.clone()));
        if grant
            .as_ref()
            .is_some_and(|grant| GRANTS.with_borrow(|grants| grants.contains(grant)))
        {
            open_outside(&url);
            return Ok(());
        }
        let id = NEXT.get();
        NEXT.set(id + 1);
        let id = format!("wk-external-{id}");
        let request = external_app_request(&ExternalApp {
            id: &id,
            url: &url,
            scheme: &scheme,
            origin: origin.as_deref(),
            app: app.as_deref(),
            app_path: path.as_deref(),
            rememberable: grant.is_some(),
        });
        if app.is_some() {
            OUTSIDE.with_borrow_mut(|outside| outside.insert(id, Outside { tab, url, grant }));
        }
        self.emit(WebKitEvent::Page(PageEvent::ExternalApp(request)));
        Ok(())
    }

    fn shown(&self) -> bool {
        self.placed.borrow().is_some()
    }

    pub(super) fn tell_security(&self) {
        let url = self.source();
        let level = match url.split_once(':').map(|(scheme, _)| scheme) {
            Some("https") if self.broken_certificate.get() => "certificateError",
            Some("https") if self.mixed.get() => "mixed",
            Some("https") => "secure",
            Some("http") => "insecure",
            Some("file") => "local",
            _ => "none",
        };
        let mut told = json!({
            "url": url,
            "origin": crate::site_settings::origin_of(&url),
            "level": level,
            "isEV": false,
        });
        if let Some(certificate) = self.certificate.borrow().clone() {
            told["certificate"] = certificate;
        }
        self.emit(WebKitEvent::Page(PageEvent::Security(told)));
    }

    pub(super) fn security_changed(&self, event: &Value) {
        let Some(seen) = event.get("visibleSecurityState") else {
            return;
        };
        let state = seen.get("securityState").and_then(Value::as_str);
        let certificate = seen.get("certificateSecurityState");
        let failed = certificate
            .and_then(|facts| facts.get("certificateNetworkError"))
            .and_then(Value::as_str)
            .is_some_and(|error| !error.is_empty());
        let mixed =
            seen.get("securityStateIssueIds")
                .and_then(Value::as_array)
                .is_some_and(|issues| {
                    issues.iter().filter_map(Value::as_str).any(|issue| {
                        issue.contains("mixed-content") || issue.contains("mixed-form")
                    })
                });
        self.broken_certificate
            .set(failed || state == Some("insecure-broken"));
        self.mixed.set(mixed);
        *self.certificate.borrow_mut() = certificate.map(|facts| {
            json!({
                "subject": facts.get("subjectName"),
                "issuer": facts.get("issuer"),
                "validFrom": facts.get("validFrom"),
                "validTo": facts.get("validTo"),
            })
        });
        self.tell_security();
    }
}

pub fn resolve_external(id: &str, open: bool, remember: bool) {
    let Some(asked) = OUTSIDE.with_borrow_mut(|outside| outside.remove(id)) else {
        return;
    };
    if !open {
        return;
    }
    if remember && let Some(grant) = asked.grant {
        GRANTS.with_borrow_mut(|grants| grants.insert(grant));
    }
    open_outside(&asked.url);
}

pub fn forget_external_asks(tab: &TabId) {
    OUTSIDE.with_borrow_mut(|outside| outside.retain(|_, asked| asked.tab != *tab));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_permission_kinds_use_the_names_the_prompts_know() {
        for (kind, name) in [
            (COREWEBVIEW2_PERMISSION_KIND_CAMERA, Some("camera")),
            (COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, Some("location")),
            (
                COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ,
                Some("clipboard"),
            ),
            (COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY, None),
        ] {
            assert_eq!(kind_name(kind), name);
        }
    }

    #[test]
    fn a_scheme_nothing_opens_has_no_app() {
        assert_eq!(
            handler_of("ardia-no-such-scheme", ASSOCSTR_FRIENDLYAPPNAME),
            None
        );
    }
}
