use super::*;
use state::tabs::Tab;
use state::{ProfileId, WindowId};

fn tab(profile: ProfileId, url: &str) -> Tab {
    Tab::new(TabId::new("t1"), WindowId::new("w1"), profile, url, 0)
}

#[test]
fn an_engine_that_does_not_confirm_a_file_free_session_has_it_closed() {
    for reply in [
        json!({ "session": 7, "targetId": "t" }),
        json!({ "session": 7, "targetId": "t", "localFiles": true }),
        json!({ "session": 7, "targetId": "t", "localFiles": "false" }),
        json!({ "session": 7, "targetId": "t", "localFiles": false }),
        json!({ "session": 7, "targetId": "t", "localFiles": false, "visibleUrl": "https://example.com/" }),
        json!({ "session": 7, "targetId": "t", "localFiles": false, "committedUrl": "https://example.com/" }),
    ] {
        let mut closed = None;
        let shaped = shape_opened(&reply, "p".into(), |session| closed = Some(session));
        assert_eq!(shaped, Err(FILE_ACCESS_UNCONFIRMED.to_owned()), "{reply}");
        assert_eq!(
            closed,
            Some(7),
            "the unconfirmed session is closed: {reply}"
        );
    }
    let mut closed = None;
    let shaped = shape_opened(
        &json!({
            "session": 7,
            "targetId": "t",
            "localFiles": false,
            "visibleUrl": "https://example.com/",
            "committedUrl": "https://example.com/"
        }),
        "p".into(),
        |session| closed = Some(session),
    );
    assert_eq!(
        shaped,
        Ok(json!({ "session": 7, "targetId": "t", "profile": "p" }))
    );
    assert_eq!(closed, None);
    let mut closed = None;
    assert!(shape_opened(&json!({}), "p".into(), |session| closed = Some(session)).is_err());
    assert_eq!(closed, None);
}

#[test]
fn stale_tab_state_still_closes_and_refuses_privileged_or_file_live_targets() {
    let normal = ProfileId::default_profile();
    let stale = tab(normal, "https://example.com/");
    assert_eq!(open_refusal(Some(&stale)), None);

    for (visible, committed, expected) in [
        (
            "chrome-extension://abcdefghijklmnopabcdefghijklmnop/bg.html",
            "https://example.com/",
            PRIVILEGED_PAGE_TAB,
        ),
        (
            "https://example.com/",
            "chrome-extension://abcdefghijklmnopabcdefghijklmnop/bg.html",
            PRIVILEGED_PAGE_TAB,
        ),
        (
            "ardia://settings",
            "https://example.com/",
            PRIVILEGED_PAGE_TAB,
        ),
        (
            "https://example.com/",
            "devtools://devtools/bundled/inspector.html",
            PRIVILEGED_PAGE_TAB,
        ),
        ("https://example.com/", "file:///etc/passwd", LOCAL_FILE_TAB),
        ("file:///etc/passwd", "https://example.com/", LOCAL_FILE_TAB),
    ] {
        let mut closed = None;
        let reply = json!({
            "session": 11,
            "targetId": "t",
            "localFiles": false,
            "visibleUrl": visible,
            "committedUrl": committed,
        });
        let shaped = shape_opened(&reply, "p".into(), |session| closed = Some(session));
        assert_eq!(shaped, Err(expected.to_owned()), "{visible} / {committed}");
        assert_eq!(
            closed,
            Some(11),
            "stale tab attach must close refused live target: {visible} / {committed}"
        );
    }
}

#[test]
fn plugin_devtools_never_open_on_a_tab_showing_a_local_file() {
    let normal = ProfileId::default_profile();
    for url in [
        "file:///etc/passwd",
        "  FILE:///Users/me/.ssh/id_ed25519",
        "File://localhost/tmp/x.html",
    ] {
        assert_eq!(
            open_refusal(Some(&tab(normal.clone(), url))),
            Some(LOCAL_FILE_TAB),
            "{url}"
        );
    }
    assert_eq!(
        open_refusal(Some(&tab(normal.clone(), "https://example.com/"))),
        None
    );
    assert_eq!(
        open_refusal(Some(&tab(normal.clone(), "https://example.com/file:x"))),
        None
    );
    assert_eq!(
        open_refusal(Some(&tab(normal.clone(), "data:text/html,hello"))),
        None
    );
    assert_eq!(
        open_refusal(Some(&tab(normal.clone(), "blob:https://example.com/1234"))),
        None
    );
    for url in [
        "ardia://settings",
        "ARDIA://plugins",
        "ardia://newtab",
        "chrome://settings",
        "chrome-untrusted://terminal",
        "chrome-extension://abcdefghijklmnopabcdefghijklmnop/bg.html",
        "blob:chrome-extension://abcdefghijklmnopabcdefghijklmnop/1234",
        "blob:file:///etc/passwd",
        "devtools://devtools/bundled/inspector.html",
        "view-source:https://example.com/",
    ] {
        assert_eq!(
            open_refusal(Some(&tab(normal.clone(), url))),
            Some(PRIVILEGED_PAGE_TAB),
            "{url}"
        );
    }
    let private = ProfileId::incognito(&WindowId::new("w1"), &normal);
    assert_eq!(
        open_refusal(Some(&tab(private, "https://example.com/"))),
        Some(PRIVATE_OR_MISSING)
    );
    assert_eq!(open_refusal(None), Some(PRIVATE_OR_MISSING));
}
