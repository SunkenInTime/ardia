use serde_json::Value;

use crate::synthetic_input::{NativeScroll, Step};

pub(crate) const DELIVERS_NATIVE_INPUT: bool = false;

pub(crate) fn needs_mixed_scroll_sequence(_steps: &[Step]) -> bool {
    false
}

pub(crate) fn add_status(_status: &mut Value) {}

pub fn deliver_through_appkit(_window_number: isize, _step: &Step) -> bool {
    false
}

pub fn post_native_scrolls(_window_number: isize, _scrolls: &[NativeScroll]) -> usize {
    0
}

#[cfg(test)]
mod tests {
    use crate::synthetic_input::{needs_appkit_sequence, parse, requested};
    use serde_json::json;

    #[test]
    fn mixed_scrolls_stay_on_the_platform_input_path() {
        let steps = parse(&json!({ "actions": [
            { "type": "scroll", "native": true, "x": 3, "y": 4, "dy": -20 },
            { "type": "click", "x": 3, "y": 4 }
        ]}))
        .unwrap();
        assert!(!needs_appkit_sequence(&steps));
        assert!(needs_appkit_sequence(
            &crate::synthetic_input::tests::native_key_batch()
        ));
    }

    #[test]
    fn steps_only_a_mac_can_deliver_are_refused_instead_of_dropped() {
        let click = json!({ "type": "click", "x": 3, "y": 4 });
        for native in [
            json!({ "type": "scroll", "native": true, "x": 3, "y": 4, "dy": -20 }),
            json!({ "type": "click", "native": true, "x": 3, "y": 4 }),
            json!({ "type": "drag", "native": true, "x": 3, "y": 4 }),
            json!({ "type": "key", "native": true, "key": "escape" }),
            json!({ "type": "insert_text", "text": "a" }),
            json!({ "type": "mark_text", "text": "a" }),
            json!({ "type": "unmark_text" }),
            json!({ "type": "focus_view" }),
        ] {
            for params in [native.clone(), json!({ "actions": [click, native] })] {
                let refusal = requested(&params).expect_err("nothing here can deliver it");
                assert_eq!(refusal.code, "refused", "{params}");
            }
        }
        let scroll = json!({ "type": "scroll", "x": 3, "y": 4, "dy": -20 });
        assert_eq!(
            requested(&json!({ "actions": [click, scroll] }))
                .unwrap()
                .len(),
            4
        );
        let malformed = requested(&json!({ "type": "scroll", "native": true }));
        assert_eq!(malformed.unwrap_err().code, "bad_request");
    }
}
