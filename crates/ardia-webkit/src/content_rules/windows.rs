use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use ardia_content_rules::user_filters::{self, UserFilters};
use ardia_content_rules::{Bundled, Ruleset, Settings, note_change, trusted, wanted_rulesets};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    BrowserExtensionEnableCompletedHandler, BrowserExtensionRemoveCompletedHandler,
    ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
    WebResourceRequestedEventHandler,
};
use windows::core::{BOOL, HSTRING, Interface as _, PWSTR, w};

use crate::page::{blocker_page, off_the_main_thread, open_webs, reached};

const FOLDER: &str = "ubol";
const RECORD: &str = "blocker.json";
const CONFIGURE: &str = include_str!("../../assets/edge/blocker.js");
const KNOWN_BLOCKER_WAIT_MS: u32 = 250;
const NEW_BLOCKER_WAIT_MS: u32 = 0;

type Then = Box<dyn FnOnce()>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Installed {
    id: String,
    folder: String,
    applied: String,
}

#[derive(Default)]
struct Blocker {
    started: bool,
    loaded: bool,
    settings: Settings,
    known: bool,
    user: UserFilters,
    text: String,
    folder: Option<PathBuf>,
    record: Option<PathBuf>,
    bundled: Option<Arc<Bundled>>,
    installed: BTreeMap<String, Installed>,
    ready: HashSet<String>,
    waiting: HashMap<String, Vec<Then>>,
    when_loaded: Vec<Then>,
    hosts: Option<Rc<HashSet<String>>>,
    hosts_for: Vec<String>,
}

thread_local! {
    static BLOCKER: RefCell<Blocker> = RefCell::default();
}

fn with<R>(run: impl FnOnce(&mut Blocker) -> R) -> R {
    BLOCKER.with_borrow_mut(run)
}

fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut value = PWSTR::null();
    match read(&mut value) {
        Ok(()) => webview2_com::take_pwstr(value),
        Err(_) => String::new(),
    }
}

fn shipped() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let folder = exe
        .parent()?
        .join("Resources")
        .join("Extensions")
        .join(FOLDER);
    folder.join("manifest.json").is_file().then_some(folder)
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    #[serde(default)]
    enabled: bool,
}

fn bundled(folder: &Path) -> Option<Bundled> {
    let read = |name: &str| std::fs::read(folder.join(name)).ok();
    let manifest: Value = serde_json::from_slice(&read("manifest.json")?).ok()?;
    let listed: Vec<Listed> =
        serde_json::from_slice(&read("rulesets/ruleset-details.json")?).ok()?;
    Some(Bundled {
        version: manifest.get("version")?.as_str()?.to_owned(),
        rulesets: listed
            .into_iter()
            .map(|list| Ruleset {
                id: list.id,
                enabled: list.enabled,
                scriptlets: None,
            })
            .collect(),
        ..Bundled::default()
    })
}

struct Loaded {
    folder: Option<PathBuf>,
    bundled: Option<Bundled>,
    installed: BTreeMap<String, Installed>,
}

pub fn start(data_dir: Option<&Path>, _: Option<PathBuf>) {
    if with(|blocker| std::mem::replace(&mut blocker.started, true)) {
        return;
    }
    let record = data_dir.map(|dir| dir.join("Edge").join(RECORD));
    with(|blocker| blocker.record.clone_from(&record));
    off_the_main_thread(
        "edge-blocker-load",
        move || {
            let folder = shipped();
            Loaded {
                bundled: folder.as_deref().and_then(bundled),
                installed: record
                    .and_then(|record| std::fs::read(record).ok())
                    .and_then(|data| serde_json::from_slice(&data).ok())
                    .unwrap_or_default(),
                folder,
            }
        },
        |loaded| {
            let then = with(|blocker| {
                blocker.loaded = true;
                if let Some(loaded) = loaded {
                    if loaded.folder.is_none() {
                        log::warn!("this build has no ad blocker for pages in Edge");
                    }
                    blocker.folder = loaded.folder;
                    blocker.bundled = loaded.bundled.map(Arc::new);
                    blocker.installed = loaded.installed;
                }
                std::mem::take(&mut blocker.when_loaded)
            });
            for then in then {
                then();
            }
        },
    );
}

fn when_loaded(then: Then) {
    let now = with(|blocker| {
        if blocker.loaded || !blocker.started {
            return Some(then);
        }
        blocker.when_loaded.push(then);
        None
    });
    if let Some(then) = now {
        then();
    }
}

fn save_record() {
    let (record, installed) = with(|blocker| (blocker.record.clone(), blocker.installed.clone()));
    let Some(record) = record else {
        return;
    };
    off_the_main_thread(
        "edge-blocker-save",
        move || {
            let Ok(data) = serde_json::to_vec(&installed) else {
                return;
            };
            let partial = record.with_extension("partial");
            if std::fs::write(&partial, data).is_ok() && std::fs::rename(&partial, &record).is_err()
            {
                let _ = std::fs::remove_file(&partial);
            }
        },
        |_| {},
    );
}

pub fn settings_changed(info: Value) {
    let changed = with(|blocker| {
        let next = note_change(&blocker.settings, &info);
        let changed = !blocker.known || next != blocker.settings;
        blocker.known = true;
        blocker.settings = next;
        changed
    });
    if changed {
        reconfigure();
    }
}

pub fn user_filters_text(text: String) {
    if with(|blocker| blocker.text == text) {
        return;
    }
    let kept = text.clone();
    off_the_main_thread(
        "edge-user-filters",
        move || {
            if text.trim().is_empty() {
                UserFilters::default()
            } else {
                user_filters::parse(&text)
            }
        },
        move |parsed| {
            with(|blocker| {
                blocker.user = parsed.unwrap_or_default();
                blocker.text = kept;
            });
            reconfigure();
        },
    );
}

fn reconfigure() {
    let profiles: Vec<String> =
        with(|blocker| std::mem::take(&mut blocker.ready).into_iter().collect());
    for profile in profiles {
        if let Some(web) = open_webs(&profile, false).into_iter().next() {
            prepare(&profile, false, &web, Box::new(|| {}));
        }
    }
}

pub fn blocking_enabled() -> bool {
    with(|blocker| blocker.settings.enabled)
}

pub fn is_filtering() -> bool {
    with(|blocker| blocker.settings.enabled && blocker.folder.is_some())
}

pub fn host_trusted(host: &str) -> bool {
    with(|blocker| trusted(&blocker.settings, host))
}

pub fn state() -> Value {
    with(|blocker| {
        json!({
            "filtering": blocker.settings.enabled && blocker.folder.is_some(),
            "version": blocker.bundled.as_ref().map(|bundled| bundled.version.clone()),
            "profiles": blocker.ready.len(),
        })
    })
}

pub fn loads_waiting() -> usize {
    with(|blocker| blocker.waiting.values().map(Vec::len).sum())
}

fn wanted() -> Value {
    with(|blocker| {
        json!({
            "lists": wanted_rulesets(blocker.bundled.as_deref(), &blocker.settings),
            "allowed": blocker.settings.allowed_hosts,
            "hide": blocker
                .user
                .hide
                .iter()
                .filter(|(host, _)| !host.is_empty() && host.as_str() != "*")
                .collect::<BTreeMap<_, _>>(),
            "text": blocker.text,
        })
    })
}

fn fingerprint(wanted: &Value) -> String {
    let version = with(|blocker| {
        blocker
            .bundled
            .as_ref()
            .map(|bundled| bundled.version.clone())
            .unwrap_or_default()
    });
    user_filters::digest_of(&format!("{version}\n{wanted}"))
}

fn finish(profile: &str) {
    log::debug!("Edge's ad blocker is ready");
    let waiting = with(|blocker| {
        blocker.ready.insert(profile.to_owned());
        blocker.waiting.remove(profile).unwrap_or_default()
    });
    for then in waiting {
        then();
    }
}

pub(crate) fn prepare(profile: &str, private: bool, web: &ICoreWebView2, then: Then) {
    let (profile, web) = (profile.to_owned(), web.clone());
    when_loaded(Box::new(move || {
        if private {
            guard_with_hosts(&web, None, then);
        } else {
            prepare_profile(profile, web, then);
        }
    }));
}

fn run_once(slot: &RefCell<Option<Then>>) {
    let then = slot.borrow_mut().take();
    if let Some(then) = then {
        then();
    }
}

fn prepare_profile(profile: String, web: ICoreWebView2, then: Then) {
    let Some(folder) = with(|blocker| blocker.folder.clone()) else {
        return then();
    };
    if with(|blocker| blocker.ready.contains(&profile)) {
        return then();
    }
    let slot = Rc::new(RefCell::new(Some(then)));
    let late = slot.clone();
    let (first, installed) = with(|blocker| {
        let waiting = blocker.waiting.entry(profile.clone()).or_default();
        waiting.push(Box::new(move || run_once(&slot)));
        (waiting.len() == 1, blocker.installed.contains_key(&profile))
    });
    let wait = if installed {
        KNOWN_BLOCKER_WAIT_MS
    } else {
        NEW_BLOCKER_WAIT_MS
    };
    let (guarded, owner) = (web.clone(), profile.clone());
    crate::page::after(wait, move || {
        if late.borrow().is_none() {
            return;
        }
        log::info!("a page in Edge opened before its ad blocker was ready");
        ardia_telemetry::counts::count("edge_pages_before_their_blocker");
        guard_with_hosts(&guarded, Some(owner), Box::new(move || run_once(&late)));
    });
    if !first {
        return;
    }
    let store = web
        .cast::<ICoreWebView2_13>()
        .and_then(|web| unsafe { web.Profile() })
        .and_then(|store| store.cast::<ICoreWebView2Profile7>());
    let Ok(store) = store else {
        log::info!("this Edge can't run an ad blocker in its web view");
        return finish(&profile);
    };
    log::debug!("looking for Edge's ad blocker");
    find(store, profile, folder);
}

fn find(store: ICoreWebView2Profile7, profile: String, folder: PathBuf) {
    let adding = store.clone();
    let owner = profile.clone();
    let asked = unsafe {
        store.GetBrowserExtensions(&ProfileGetBrowserExtensionsCompletedHandler::create(
            Box::new(move |result, list| {
                let known = with(|blocker| blocker.installed.get(&profile).cloned());
                let here = folder.to_string_lossy().into_owned();
                let mut found = None;
                if let (Ok(()), Some(list)) = (result, list) {
                    let mut count = 0;
                    let _ = list.Count(&mut count);
                    for at in 0..count {
                        let Ok(extension) = list.GetValueAtIndex(at) else {
                            continue;
                        };
                        let id = text(|out| extension.Id(out));
                        match &known {
                            Some(known) if known.id == id && known.folder == here => {
                                found = Some(extension);
                            }
                            _ if text(|out| extension.Name(out)).contains("uBO") => {
                                let _ = extension.Remove(
                                    &BrowserExtensionRemoveCompletedHandler::create(Box::new(
                                        |_| Ok(()),
                                    )),
                                );
                            }
                            _ => {}
                        }
                    }
                }
                match found {
                    Some(extension) => settle(extension, profile.clone(), here, false),
                    None => add(&adding, profile.clone(), here),
                }
                Ok(())
            }),
        ))
    };
    if asked.is_err() {
        finish(&owner);
    }
}

fn add(store: &ICoreWebView2Profile7, profile: String, folder: String) {
    let owner = profile.clone();
    let path = HSTRING::from(folder.as_str());
    let asked = unsafe {
        store.AddBrowserExtension(
            &path,
            &ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
                move |result, extension| {
                    match (result, extension) {
                        (Ok(()), Some(extension)) => {
                            settle(extension, profile.clone(), folder.clone(), true)
                        }
                        (result, _) => {
                            log::warn!("Edge's ad blocker wasn't added: {:?}", result.err());
                            ardia_telemetry::counts::count("edge_blocker_not_added");
                            finish(&profile);
                        }
                    }
                    Ok(())
                },
            )),
        )
    };
    if asked.is_err() {
        finish(&owner);
    }
}

fn settle(extension: ICoreWebView2BrowserExtension, profile: String, folder: String, new: bool) {
    let id = text(|out| unsafe { extension.Id(out) });
    let on = blocking_enabled();
    let mut running = BOOL(0);
    let _ = unsafe { extension.IsEnabled(&mut running) };
    let next = {
        let (profile, id) = (profile.clone(), id.clone());
        move || {
            if on {
                configure(profile, id, folder, new);
            } else {
                finish(&profile);
            }
        }
    };
    if running.as_bool() == on {
        return next();
    }
    let slot = Rc::new(Cell::new(Some(next)));
    let answer = slot.clone();
    let asked = unsafe {
        extension.Enable(
            on,
            &BrowserExtensionEnableCompletedHandler::create(Box::new(move |_| {
                if let Some(next) = answer.take() {
                    next();
                }
                Ok(())
            })),
        )
    };
    if asked.is_err()
        && let Some(next) = slot.take()
    {
        next();
    }
}

fn configure(profile: String, id: String, folder: String, new: bool) {
    let wanted = wanted();
    let applied = fingerprint(&wanted);
    let settled = !new
        && with(|blocker| {
            blocker
                .installed
                .get(&profile)
                .is_some_and(|known| known.id == id && known.applied == applied)
        });
    if settled {
        return finish(&profile);
    }
    log::debug!("Edge's ad blocker is taking its settings, new {new}");
    let code = format!("({CONFIGURE})({wanted})");
    let page = format!("chrome-extension://{id}/dashboard.html");
    blocker_page(&profile.clone(), &page, code, move |answer| {
        let took = answer.as_deref() == Some("ready");
        if took {
            with(|blocker| {
                blocker.installed.insert(
                    profile.clone(),
                    Installed {
                        id,
                        folder,
                        applied,
                    },
                )
            });
            save_record();
        } else {
            log::warn!("Edge's ad blocker didn't take its settings: {answer:?}");
            ardia_telemetry::counts::count("edge_blocker_not_configured");
        }
        finish(&profile);
    });
}

fn plain_hosts(folder: &Path, lists: &[String]) -> HashSet<String> {
    let mut hosts = HashSet::new();
    for list in lists {
        let path = folder
            .join("rulesets")
            .join("main")
            .join(format!("{list}.json"));
        let rules: Vec<Value> = std::fs::read(path)
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        for rule in &rules {
            hosts.extend(hosts_of(rule));
        }
    }
    hosts
}

fn hosts_of(rule: &Value) -> Vec<String> {
    let blocks = rule.pointer("/action/type").and_then(Value::as_str) == Some("block");
    let Some(condition) = rule.get("condition").and_then(Value::as_object) else {
        return Vec::new();
    };
    let plain = condition
        .keys()
        .all(|key| matches!(key.as_str(), "requestDomains" | "domainType"));
    if !blocks || !plain {
        return Vec::new();
    }
    condition
        .get("requestDomains")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn listed(hosts: &HashSet<String>, host: &str) -> bool {
    let mut rest = host;
    loop {
        if hosts.contains(rest) {
            return true;
        }
        match rest.split_once('.') {
            Some((_, parent)) if parent.contains('.') => rest = parent,
            _ => return false,
        }
    }
}

fn same_party(a: &str, b: &str) -> bool {
    ardia_content_rules::covers(a, b) || ardia_content_rules::covers(b, a)
}

fn refuses(hosts: &HashSet<String>, page: &str, request: &str) -> bool {
    !request.is_empty()
        && !page.is_empty()
        && !same_party(page, request)
        && listed(hosts, request)
        && !host_trusted(page)
}

fn guard_with_hosts(web: &ICoreWebView2, until_ready: Option<String>, then: Then) {
    let lists = with(|blocker| wanted_rulesets(blocker.bundled.as_deref(), &blocker.settings));
    let known = with(|blocker| {
        (blocker.hosts_for == lists)
            .then(|| blocker.hosts.clone())
            .flatten()
    });
    let folder = with(|blocker| blocker.folder.clone());
    if let Some(hosts) = known {
        watch_requests(web, hosts, until_ready);
        return then();
    }
    let Some(folder) = folder else {
        return then();
    };
    let web = web.clone();
    let asked = lists.clone();
    off_the_main_thread(
        "edge-host-blocker",
        move || plain_hosts(&folder, &asked),
        move |hosts| {
            let hosts = Rc::new(hosts.unwrap_or_default());
            with(|blocker| {
                blocker.hosts = Some(hosts.clone());
                blocker.hosts_for = lists;
            });
            watch_requests(&web, hosts, until_ready);
            then();
        },
    );
}

fn stop_watching(web: &ICoreWebView2, token: i64) {
    let _ = unsafe { web.remove_WebResourceRequested(token) };
    if let Ok(all) = web.cast::<ICoreWebView2_22>() {
        let _ = unsafe {
            all.RemoveWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )
        };
    }
}

fn watch_requests(web: &ICoreWebView2, hosts: Rc<HashSet<String>>, until_ready: Option<String>) {
    if until_ready
        .as_ref()
        .is_some_and(|profile| with(|blocker| blocker.ready.contains(profile)))
    {
        return;
    }
    let watched = web.cast::<ICoreWebView2_22>().and_then(|all| unsafe {
        all.AddWebResourceRequestedFilterWithRequestSourceKinds(
            w!("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
            COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
        )
    });
    if let Err(problem) = watched {
        log::info!("this page in Edge opens without an ad blocker: {problem}");
        return;
    }
    let mut token = 0i64;
    let host_of = |url: &str| {
        url::Url::parse(url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_default()
    };
    let _ = unsafe {
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |web, args| {
                let (Some(web), Some(args)) = (web, args) else {
                    return Ok(());
                };
                if !blocking_enabled() {
                    return Ok(());
                }
                let request = text(|out| args.Request()?.Uri(out));
                let page = text(|out| web.Source(out));
                if refuses(&hosts, &host_of(&page), &host_of(&request))
                    && let Some(refused) = reached(|environment| {
                        environment.CreateWebResourceResponse(None, 403, w!("Blocked"), w!(""))
                    })
                {
                    args.SetResponse(&refused?)?;
                }
                Ok(())
            })),
            &mut token,
        )
    };
    if let Some(profile) = until_ready {
        let web = web.clone();
        with(|blocker| {
            blocker
                .waiting
                .entry(profile)
                .or_default()
                .push(Box::new(move || stop_watching(&web, token)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_private_page_loses_only_listed_third_parties() {
        let hosts: HashSet<String> = ["ads.example", "tracker.net"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        assert!(refuses(&hosts, "news.com", "cdn.ads.example"));
        assert!(refuses(&hosts, "news.com", "tracker.net"));
        assert!(!refuses(&hosts, "news.com", "example"));
        assert!(!refuses(&hosts, "news.com", "notads.example.org"));
        assert!(!refuses(&hosts, "tracker.net", "www.tracker.net"));
        assert!(!refuses(&hosts, "", "tracker.net"));
    }

    #[test]
    fn only_rules_with_nothing_but_domains_become_hosts() {
        let plain = json!({ "action": { "type": "block" }, "condition": { "requestDomains": ["a.com"], "domainType": "thirdParty" } });
        let narrowed = json!({ "action": { "type": "block" }, "condition": { "requestDomains": ["b.com"], "resourceTypes": ["script"] } });
        let allowed =
            json!({ "action": { "type": "allow" }, "condition": { "requestDomains": ["c.com"] } });
        assert_eq!(hosts_of(&plain), ["a.com"]);
        assert!(hosts_of(&narrowed).is_empty());
        assert!(hosts_of(&allowed).is_empty());
    }
}
