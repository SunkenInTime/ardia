use webview2_com::WebResourceRequestedEventHandler;
use windows::core::w;

use super::*;
use crate::page::reached;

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

pub(super) fn guard_with_hosts(web: &ICoreWebView2, until_ready: Option<String>, then: Then) {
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
