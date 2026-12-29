use gpui::TestAppContext;
use state::Action;

use super::support::Browser;
use crate::mock::HostCall;

fn typed_navigations(browser: &Browser) -> Vec<(state::TabId, String)> {
    browser
        .host
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            HostCall::TypedNavigation { tab, url } => Some((tab, url)),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn enter_in_the_command_bar_reports_the_typed_address_before_navigating(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let tab = browser.active();
    browser.keys(cx, "cmd-l");
    browser.typed(cx, "gmail.com");
    browser.keys(cx, "enter");
    cx.run_until_parked();
    let calls = browser.host.calls();
    let typed_at = calls
        .iter()
        .position(|call| matches!(call, HostCall::TypedNavigation { tab: t, .. } if *t == tab));
    let navigated_at = calls
        .iter()
        .position(|call| matches!(call, HostCall::Navigate { tab: t, .. } if *t == tab));
    assert!(typed_at.is_some() && typed_at < navigated_at, "{calls:?}");
    let navigations = typed_navigations(&browser);
    assert!(
        navigations
            .iter()
            .any(|(t, url)| *t == tab && url.starts_with("https://gmail.com")),
        "{navigations:?}"
    );
}

#[gpui::test]
fn a_remembered_typed_redirect_completes_inline_in_the_bar(cx: &mut TestAppContext) {
    let browser = Browser::open(cx);
    let profile = browser
        .state()
        .window(browser.window.as_str())
        .map(|w| w.profile_id.clone())
        .expect("a profile");
    browser.act(
        cx,
        Action::RecordTypedRedirect {
            profile,
            url: "https://gmail.com/".into(),
            target_url: "https://mail.google.com/mail/u/0/".into(),
            title: "Inbox - Gmail".into(),
            favicon: None,
            counts_visit: true,
        },
    );
    browser.keys(cx, "cmd-l");
    browser.typed(cx, "gma");
    let (completion, first) = browser.view(cx, |view| {
        (
            view.panel.shown_completion().to_owned(),
            view.panel
                .result
                .items
                .first()
                .and_then(|s| s.url())
                .map(str::to_owned),
        )
    });
    assert_eq!(completion, "il.com");
    assert_eq!(first.as_deref(), Some("https://gmail.com/"));
}
