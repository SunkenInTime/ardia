use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use futures::FutureExt as _;
use futures::channel::oneshot;
use futures::future::LocalBoxFuture;
use webview2_com::GetCookiesCompletedHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use windows::core::{BOOL, HSTRING, Interface as _, PCWSTR, PWSTR};

use super::{
    MAX_WEBKIT_COOKIES, MutationSubmitted, PageCookie, StillWanted, StorageChange, WebKitRead,
    WebKitWritten, bare_domain, cookie_key, covered_by, now_ms, same_registrable_site_in,
    suffix_subdomain_of, verified_cookie_writes, write_allowed,
};
use crate::page::{protocol, used_before, web_for_profile};

fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut value = PWSTR::null();
    match read(&mut value) {
        Ok(()) => webview2_com::take_pwstr(value),
        Err(_) => String::new(),
    }
}

fn flag(read: impl FnOnce(*mut BOOL) -> windows::core::Result<()>) -> bool {
    let mut value = BOOL(0);
    read(&mut value).is_ok() && value.as_bool()
}

fn kept_apart(profile: &str) -> bool {
    crate::site_gate::private_profile(profile) || !used_before()
}

async fn web_of(profile: &str) -> Option<ICoreWebView2> {
    let (answer, reply) = oneshot::channel();
    web_for_profile(
        profile,
        false,
        Box::new(move |web| {
            let _ = answer.send(web);
        }),
    );
    reply.await.ok().flatten()
}

fn manager(web: &ICoreWebView2) -> Option<ICoreWebView2CookieManager> {
    let web = web.cast::<ICoreWebView2_2>().ok()?;
    unsafe { web.CookieManager() }.ok()
}

async fn all_cookies(jar: &ICoreWebView2CookieManager) -> Option<Vec<ICoreWebView2Cookie>> {
    let (answer, reply) = oneshot::channel();
    let answer = Rc::new(RefCell::new(Some(answer)));
    let told = answer.clone();
    let asked = unsafe {
        jar.GetCookies(
            PCWSTR::null(),
            &GetCookiesCompletedHandler::create(Box::new(move |result, list| {
                let found = result.ok().and(list).map(|list| {
                    let mut count = 0;
                    let _ = list.Count(&mut count);
                    (0..count)
                        .filter_map(|at| list.GetValueAtIndex(at).ok())
                        .collect::<Vec<_>>()
                });
                if let Some(answer) = told.borrow_mut().take() {
                    let _ = answer.send(found);
                }
                Ok(())
            })),
        )
    };
    if asked.is_err() {
        return None;
    }
    reply.await.ok().flatten()
}

fn entry(cookie: &ICoreWebView2Cookie) -> PageCookie {
    let mut expires = -1.0;
    let mut same_site = COREWEBVIEW2_COOKIE_SAME_SITE_KIND::default();
    unsafe {
        let _ = cookie.Expires(&mut expires);
        let _ = cookie.SameSite(&mut same_site);
    }
    PageCookie {
        name: text(|out| unsafe { cookie.Name(out) }),
        value: text(|out| unsafe { cookie.Value(out) }),
        domain: text(|out| unsafe { cookie.Domain(out) }),
        path: text(|out| unsafe { cookie.Path(out) }),
        expires,
        session: flag(|out| unsafe { cookie.IsSession(out) }),
        http_only: flag(|out| unsafe { cookie.IsHttpOnly(out) }),
        secure: flag(|out| unsafe { cookie.IsSecure(out) }),
        same_site: match same_site {
            COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT => Some("Strict".into()),
            COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX => Some("Lax".into()),
            _ => None,
        },
        partition_key: None,
        partition_key_opaque: None,
    }
}

fn made(
    jar: &ICoreWebView2CookieManager,
    cookie: &PageCookie,
    now_seconds: f64,
) -> Option<ICoreWebView2Cookie> {
    let partitioned = cookie
        .partition_key
        .as_ref()
        .is_some_and(|key| !key.is_null())
        || cookie.partition_key_opaque == Some(true);
    let lasting = !cookie.session && cookie.expires > 0.0;
    if cookie.name.is_empty()
        || cookie.domain.is_empty()
        || partitioned
        || (lasting && cookie.expires <= now_seconds)
    {
        return None;
    }
    let path = if cookie.path.is_empty() {
        "/"
    } else {
        &cookie.path
    };
    let same_site = match cookie.same_site.as_deref() {
        Some("Strict") => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_STRICT,
        Some("None") if cookie.secure => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_NONE,
        _ => COREWEBVIEW2_COOKIE_SAME_SITE_KIND_LAX,
    };
    unsafe {
        let made = jar
            .CreateCookie(
                &HSTRING::from(cookie.name.as_str()),
                &HSTRING::from(cookie.value.as_str()),
                &HSTRING::from(cookie.domain.as_str()),
                &HSTRING::from(path),
            )
            .ok()?;
        made.SetIsHttpOnly(cookie.http_only).ok()?;
        made.SetIsSecure(cookie.secure).ok()?;
        made.SetSameSite(same_site).ok()?;
        if lasting {
            made.SetExpires(cookie.expires).ok()?;
        }
        Some(made)
    }
}

pub fn read_with_cookie_completion(
    profile: &str,
    domains: &[String],
    origins: &[String],
    completed: impl FnOnce() + 'static,
    still: StillWanted,
    _: impl Fn() -> bool + 'static,
) -> LocalBoxFuture<'static, Option<WebKitRead>> {
    if kept_apart(profile) || !still() {
        return futures::future::ready(None).boxed_local();
    }
    let wanted: Vec<String> = domains
        .iter()
        .map(|domain| domain.to_lowercase())
        .filter(|domain| !domain.is_empty())
        .collect();
    let profile = profile.to_owned();
    let origins = origins.to_vec();
    async move {
        let jar = manager(&web_of(&profile).await?)?;
        let all = all_cookies(&jar).await?;
        completed();
        still().then(|| WebKitRead {
            cookies: all
                .iter()
                .map(entry)
                .filter(|cookie| covered_by(&cookie.domain, &wanted))
                .take(MAX_WEBKIT_COOKIES)
                .collect(),
            storage: origins.into_iter().map(|origin| (origin, None)).collect(),
        })
    }
    .boxed_local()
}

pub fn write_tracked(
    profile: &str,
    epoch: u64,
    set: Vec<PageCookie>,
    remove: Vec<PageCookie>,
    _: BTreeMap<String, StorageChange>,
    still: Option<StillWanted>,
    submitted: Option<MutationSubmitted>,
) -> LocalBoxFuture<'static, Option<WebKitWritten>> {
    if kept_apart(profile) {
        return futures::future::ready(None).boxed_local();
    }
    let profile = profile.to_owned();
    async move {
        let wanted =
            || write_allowed(&profile, epoch) && still.as_ref().is_none_or(|still| still());
        if !wanted() {
            return None;
        }
        let jar = manager(&web_of(&profile).await?)?;
        let now = now_ms() / 1000.0;
        let fresh: Vec<ICoreWebView2Cookie> = set
            .iter()
            .filter_map(|cookie| made(&jar, cookie, now))
            .collect();
        let all = all_cookies(&jar).await?;
        if !wanted() {
            return None;
        }
        let keys: std::collections::HashSet<String> = remove.iter().map(cookie_key).collect();
        let doomed: Vec<&ICoreWebView2Cookie> = all
            .iter()
            .filter(|cookie| !keys.is_empty() && keys.contains(&cookie_key(&entry(cookie))))
            .collect();
        if fresh.is_empty() && doomed.is_empty() {
            return Some(WebKitWritten::default());
        }
        if let Some(submitted) = &submitted {
            submitted();
        }
        unsafe {
            for cookie in doomed {
                let _ = jar.DeleteCookie(cookie);
            }
            for cookie in &fresh {
                let _ = jar.AddOrUpdateCookie(cookie);
            }
        }
        let landed: Vec<PageCookie> = all_cookies(&jar).await?.iter().map(entry).collect();
        Some(verified_cookie_writes(
            &set,
            &remove,
            &landed,
            now_ms() / 1000.0,
        ))
    }
    .boxed_local()
}

pub(super) fn cancel_queued_writes(_: &str) -> usize {
    0
}

pub struct WebKitClearSnapshot {
    profile: String,
    web: Option<ICoreWebView2>,
    cookies: Vec<ICoreWebView2Cookie>,
}

pub fn snapshot_webkit_site_clear(
    profile: &str,
    target_site: &str,
) -> LocalBoxFuture<'static, (WebKitClearSnapshot, Vec<String>, bool)> {
    let target = bare_domain(target_site);
    let nothing = |ok| {
        let empty = WebKitClearSnapshot {
            profile: String::new(),
            web: None,
            cookies: Vec::new(),
        };
        futures::future::ready((empty, Vec::new(), ok)).boxed_local()
    };
    if target.is_empty() {
        return nothing(false);
    }
    if kept_apart(profile) {
        return nothing(true);
    }
    let profile = profile.to_owned();
    async move {
        let web = web_of(&profile).await;
        let jar = web.as_ref().and_then(manager);
        let all = match &jar {
            Some(jar) => all_cookies(jar).await,
            None => None,
        };
        let ok = all.is_some();
        let cookies = all.unwrap_or_default();
        let hosts = cookies
            .iter()
            .filter_map(|cookie| suffix_subdomain_of(&entry(cookie).domain, &target))
            .collect();
        (
            WebKitClearSnapshot {
                profile,
                web,
                cookies,
            },
            hosts,
            ok,
        )
    }
    .boxed_local()
}

thread_local! {
    static ON_OTHER_PORTS: RefCell<HashMap<String, BTreeSet<String>>> = RefCell::default();
}

pub(crate) fn note_ported_origin(profile: &str, origin: &str) {
    let on_a_port = url::Url::parse(origin).is_ok_and(|origin| origin.port().is_some());
    if on_a_port && !kept_apart(profile) {
        ON_OTHER_PORTS.with_borrow_mut(|origins| {
            origins
                .entry(profile.to_owned())
                .or_default()
                .insert(origin.to_owned())
        });
    }
}

fn origins_on_other_ports(profile: &str, here: impl Fn(&str) -> bool) -> Vec<String> {
    ON_OTHER_PORTS.with_borrow(|origins| {
        origins
            .get(profile)
            .into_iter()
            .flatten()
            .filter(|origin| {
                url::Url::parse(origin)
                    .ok()
                    .and_then(|origin| origin.host_str().map(&here))
                    == Some(true)
            })
            .cloned()
            .collect()
    })
}

pub fn execute_webkit_site_clear(
    snapshot: WebKitClearSnapshot,
    target_site: &str,
    resolved: &HashMap<String, String>,
) -> LocalBoxFuture<'static, (u64, bool)> {
    let target = bare_domain(target_site);
    let Some(web) = snapshot.web else {
        return futures::future::ready((0, !target.is_empty())).boxed_local();
    };
    let resolved = resolved.clone();
    let cookies = snapshot.cookies;
    let profile = snapshot.profile;
    async move {
        let Some(jar) = manager(&web) else {
            return (0, false);
        };
        let mut hosts: BTreeSet<String> = resolved
            .keys()
            .filter(|host| same_registrable_site_in(host, &target, &resolved))
            .map(|host| bare_domain(host))
            .collect();
        hosts.insert(target.clone());
        hosts.insert(format!("www.{target}"));
        let mut deleted = 0;
        for cookie in &cookies {
            let domain = entry(cookie).domain;
            if same_registrable_site_in(&domain, &target, &resolved) {
                hosts.insert(bare_domain(&domain));
                deleted += u64::from(unsafe { jar.DeleteCookie(cookie) }.is_ok());
            }
        }
        let mut ok = true;
        let on_other_ports = origins_on_other_ports(&profile, |host| {
            hosts.contains(&bare_domain(host)) || same_registrable_site_in(host, &target, &resolved)
        });
        for origin in hosts
            .iter()
            .flat_map(|host| [format!("https://{host}"), format!("http://{host}")])
            .chain(on_other_ports)
        {
            let (answer, reply) = oneshot::channel();
            protocol(
                &web,
                "Storage.clearDataForOrigin",
                &serde_json::json!({ "origin": origin, "storageTypes": "all" }),
                move |cleared| {
                    let _ = answer.send(cleared.is_some());
                },
            );
            ok &= reply.await.unwrap_or(false);
        }
        (deleted, ok)
    }
    .boxed_local()
}
