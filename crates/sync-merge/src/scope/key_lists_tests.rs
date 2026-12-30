use super::super::*;
use serde_json::json;

const NOW: Millis = 1_795_624_452_665;

#[test]
fn key_lists_match_a_scan_in_every_order_of_writes() {
    let keys = ["a:1", "a:2", "b:1"];
    for number in 0..9usize.pow(5) {
        let mut state = ScopeState::default();
        for i in 0..5 {
            let pick = number / 9usize.pow(i) % 9;
            let key = keys[pick % 3];
            match pick / 3 {
                0 => {
                    let h = crate::format_hlc(NOW, u64::from(i), "here");
                    let v = if i % 2 == 0 { json!(i) } else { Value::Null };
                    let o = ("here".into(), 1);
                    state.put_record(key, SyncRecord { h, v, o });
                    state.put_base(key, i.to_string());
                }
                1 => {
                    state.drop_record(key);
                    state.drop_base(key);
                }
                _ => {
                    state.drop_records(&[key]);
                    state.drop_bases(&[key]);
                }
            }
            for prefix in ["a", "a:", "a:1", "b:"] {
                let of = |key: &&String| key.starts_with(prefix);
                let found = state.records_with(prefix).into_iter().map(|(key, _)| key);
                assert!(found.eq(state.records.keys().filter(of)));
                let shown = state
                    .records
                    .iter()
                    .filter(|(_, record)| !record.v.is_null());
                let shown = shown.map(|(key, _)| key).filter(of);
                assert!(state.visible(prefix).keys().eq(shown));
                let base = state.base_keys_with(prefix);
                assert!(base.iter().eq(state.base.keys().filter(of)));
            }
        }
    }
}

#[test]
fn a_visit_keeps_the_key_list_of_the_pins() {
    let mut state = ScopeState::default();
    let record = || SyncRecord {
        h: crate::format_hlc(NOW, 0, "here"),
        v: json!(1),
        o: ("here".into(), 1),
    };
    state.put_record("pin:t:1", record());
    state.put_base("pin:t:1", "1".into());
    assert_eq!(state.records_with("pin:").len(), 1);
    assert_eq!(state.base_keys_with("pin:"), ["pin:t:1"]);
    state.put_record("h:1", record());
    state.put_base("h:1", "1".into());
    assert!(state.runtime.record_keys.under("pin:").is_some());
    assert!(state.runtime.base_keys.under("pin:").is_some());
    state.put_record("pin:t:2", record());
    state.put_base("pin:t:2", "1".into());
    assert!(state.runtime.record_keys.under("pin:").is_none());
    assert!(state.runtime.base_keys.under("pin:").is_none());
}

#[test]
fn a_prefix_with_too_many_keys_is_scanned_again() {
    let mut state = ScopeState::default();
    let most = super::MOST_KEPT;
    for i in 0..=most {
        state.put_base(&format!("h:{i}"), "1".into());
    }
    assert_eq!(state.base_keys_with("h:").len(), most + 1);
    assert!(state.runtime.base_keys.under("h:").is_none());
    state.drop_base("h:0");
    assert_eq!(state.base_keys_with("h:").len(), most);
    assert!(state.runtime.base_keys.under("h:").is_some());
}
