pub use webkit::plugin_bridge::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::v3::scripts::{ScriptSet, parse_script, parse_style};
    use serde_json::json;

    #[test]
    fn private_views_get_only_plugins_allowed_in_private_windows() {
        assert!(admits(false, false));
        assert!(admits(false, true));
        assert!(admits(true, true));
        assert!(!admits(true, false));
        assert_eq!(owner_of_world(&world_name("plugin:x")), Some("plugin:x"));
        assert_eq!(owner_of_world("ardia"), None);
        assert_eq!(owner_of_world("ardia-other"), None);
    }

    #[test]
    fn live_style_sync_replaces_only_its_owners_styles() {
        let declared = vec!["https://example.com/*".to_owned()];
        let mut set = ScriptSet::default();
        set.put_style(
            parse_style(
                &json!({ "id": "look", "matches": ["https://example.com/*"], "css": "body{color:red}</style>" }),
                Some(declared.as_slice()),
                "look".into(),
            )
            .unwrap(),
        )
        .unwrap();
        set.put_script(
            parse_script(
                &json!({ "matches": ["https://example.com/*"], "code": "window.done = 1" }),
                Some(declared.as_slice()),
                "run".into(),
            )
            .unwrap(),
        )
        .unwrap();
        let owner = "plugin:p\"x";
        let scripts = set.webkit(owner, None);
        let sync = style_sync_js(owner, &scripts);
        assert!(sync.contains("old.getAttribute(mark) === \"plugin:p\\\"x\""));
        assert!(sync.contains("body{color:red}"));
        assert!(!sync.contains("window.done"), "only styles are re-applied");
        let cleared = style_sync_js(owner, &[]);
        assert!(cleared.contains("old.remove()"));
        assert!(!cleared.contains("createElement"));
        let style = scripts.iter().find(|script| script.style).unwrap();
        assert!(style.source.contains(&literal(&json!(owner))));
    }

    #[test]
    fn the_webkit_bridge_reaches_only_isolated_scripts_and_validates_frames() {
        let declared = vec!["https://example.com/*".to_owned()];
        let mut set = ScriptSet::default();
        set.put_script(
            parse_script(
                &json!({ "matches": ["https://example.com/*"], "code": "1", "world": "MAIN" }),
                Some(declared.as_slice()),
                "main".into(),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(
            set.webkit("plugin:p", Some("p"))
                .iter()
                .all(|script| !script.source.contains(HANDLER_NAME)),
            "main-world scripts never get the handler"
        );
        set.put_script(
            parse_script(
                &json!({ "matches": ["https://example.com/*"], "code": "2" }),
                Some(declared.as_slice()),
                "isolated".into(),
            )
            .unwrap(),
        )
        .unwrap();
        let scripts = set.webkit("plugin:p", Some("p"));
        assert!(scripts[0].source.contains(HANDLER_NAME));
        assert!(!scripts[0].main_world && scripts[0].at_start && scripts[0].all_frames);
        assert_eq!(set.webkit("plugin:p", None).len(), scripts.len() - 1);
        let frame =
            page_frame(r#"{"type":"request","topic":"page-seen","payload":{"a":1}}"#).unwrap();
        assert!(frame.request);
        let sent = frame.to_bridge(Some(9));
        assert_eq!(sent["source"], "content");
        assert_eq!(sent["id"], 9);
        for bad in [
            "nope",
            r#"{"type":"auth","topic":"x"}"#,
            r#"{"type":"send","topic":""}"#,
            r#"{"type":"send","topic":"a\u0001"}"#,
            r#"{"type":"send"}"#,
        ] {
            assert!(page_frame(bad).is_err(), "{bad}");
        }
        assert!(page_frame(&format!("\"{}\"", "a".repeat(MAX_MESSAGE_BYTES))).is_err());
        let (id, answer) = response_of(
            &json!({ "type": "response", "id": 4, "ok": true, "payload": { "label": "x" } }),
        )
        .unwrap();
        assert_eq!(id, 4);
        assert!(matches!(answer, Answer::Ok(text) if text == r#"{"label":"x"}"#));
        assert!(response_of(&json!({ "type": "message", "id": 4 })).is_none());
        assert!(deliver_js(&json!({ "type": "message", "topic": "t" })).contains(DELIVER));
    }

    #[test]
    fn plugin_messages_reach_tracked_iframes_in_admitted_views_only() {
        let views = [("normal", true), ("private", false)];
        let frames = [
            ("normal", "ad-frame"),
            ("private", "secret-frame"),
            ("closed", "gone-frame"),
        ];
        assert_eq!(
            message_targets(&views, &frames),
            vec![("normal", None), ("normal", Some("ad-frame"))]
        );

        let declared = vec!["https://example.com/*".to_owned()];
        let mut set = ScriptSet::default();
        set.put_script(
            parse_script(
                &json!({ "matches": ["https://example.com/*"], "code": "1", "allFrames": true }),
                Some(declared.as_slice()),
                "frames".into(),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(tracks_frames(&set.webkit("plugin:p", Some("p"))));
        assert!(!tracks_frames(&set.webkit("plugin:p", None)));
    }

    #[test]
    fn unmatched_iframes_never_push_a_bridged_frame_out_of_the_book() {
        let widget = vec!["https://widget.example.com/*".to_owned()];
        let top = vec!["https://*.example.org/*".to_owned()];
        let mut set = ScriptSet::default();
        set.put_script(
            parse_script(
                &json!({ "matches": widget, "code": "1", "allFrames": true }),
                Some(widget.as_slice()),
                "widget".into(),
            )
            .unwrap(),
        )
        .unwrap();
        set.put_script(
            parse_script(
                &json!({ "matches": top, "code": "2" }),
                Some(top.as_slice()),
                "top".into(),
            )
            .unwrap(),
        )
        .unwrap();
        let rules = set.bridge_frame_rules();
        assert_eq!(rules.len(), 1, "top-frame-only scripts get no iframes");
        let alive = |_: &String| true;
        let mut book: FrameBook<String> = FrameBook::default();
        let mut note = |frame: String, href: &str| {
            let bridged = frame_matches(&rules, href);
            book.note("plugin:p", frame, bridged, alive);
        };
        note("widget".into(), "https://widget.example.com/embed?x=1#top");
        for index in 0..MAX_FRAMES + 44 {
            note(
                format!("ad-{index}"),
                &format!("https://ads.example.net/slot/{index}"),
            );
        }
        note("sub".into(), "https://a.example.org/inner");
        let bridged = book.bridged("plugin:p", alive);
        assert_eq!(bridged, vec!["widget".to_owned()]);
        assert_eq!(book.live("plugin:p", alive).len(), MAX_FRAMES);
        let views = [("tab".to_owned(), true)];
        let frames: Vec<(String, String)> = bridged
            .into_iter()
            .map(|frame| ("tab".to_owned(), frame))
            .collect();
        assert_eq!(
            message_targets(&views, &frames),
            vec![
                ("tab".to_owned(), None),
                ("tab".to_owned(), Some("widget".to_owned()))
            ],
            "plugin messages still reach the matching iframe"
        );
    }
}
