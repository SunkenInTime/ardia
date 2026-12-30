use super::ScopeState;
use indexmap::IndexMap;
use std::collections::HashSet;
use std::sync::OnceLock;

const ONE_BY_ONE: usize = 8;

pub fn drop_keys<K: AsRef<str>, V>(map: &mut IndexMap<String, V>, keys: &[K]) -> Vec<String> {
    if keys.len() <= ONE_BY_ONE {
        return keys
            .iter()
            .filter_map(|key| map.shift_remove_entry(key.as_ref()))
            .map(|(key, _)| key)
            .collect();
    }
    if map.is_empty() {
        return Vec::new();
    }
    let gone: HashSet<&str> = keys.iter().map(AsRef::as_ref).collect();
    let mut dropped = Vec::new();
    map.retain(|key, _| {
        let keep = !gone.contains(key.as_str());
        if !keep {
            dropped.push(key.clone());
        }
        keep
    });
    dropped
}

impl ScopeState {
    pub fn drop_records<K: AsRef<str>>(&mut self, keys: &[K]) {
        self.keep_dropped(keys);
        drop_keys(&mut self.skipped_oversized, keys);
        let dropped = drop_keys(&mut self.records, keys);
        for key in &dropped {
            self.runtime.count_record_write(key, true);
        }
        if let Some((records, _)) = &mut self.runtime.touched {
            records.extend(dropped);
        }
    }

    pub fn drop_bases<K: AsRef<str>>(&mut self, keys: &[K]) {
        let dropped = drop_keys(&mut self.base, keys);
        if dropped.is_empty() {
            return;
        }
        if let Some(index) = &mut self.runtime.base_index {
            OnceLock::take(index);
        }
        for key in &dropped {
            self.count_base_write(key, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SyncRecord;
    use serde_json::json;

    fn state_of(size: usize) -> ScopeState {
        let mut state = ScopeState::default();
        for i in 0..size {
            let key = format!("{}:{i}", if i % 3 == 0 { "h" } else { "b" });
            let record = SyncRecord {
                h: format!("stamp-{i}"),
                v: json!(i),
                o: ("device".into(), i as u64),
            };
            state.records.insert(key.clone(), record);
            state.base.insert(key.clone(), i.to_string());
            if i % 5 == 0 {
                state.skipped_oversized.insert(key, format!("stamp-{i}"));
            }
        }
        state.runtime.base_index = Some(OnceLock::new());
        state.base_writes_under("h:");
        state.track_touched();
        state
    }

    fn keys_at(state: &ScopeState, step: usize) -> Vec<String> {
        let mut keys: Vec<String> = state.base.keys().rev().step_by(step).cloned().collect();
        keys.push("h:missing".into());
        keys.extend(keys.first().cloned());
        keys
    }

    #[test]
    fn only_a_write_under_the_applied_prefix_invalidates_the_hint() {
        for (prefix, key) in [
            ("bm:", "bm:1"),
            ("pin", "pin:t:1"),
            ("set:", "set:theme"),
            ("tabs:", "tabs:B"),
        ] {
            for counted in [false, true] {
                let mut state = ScopeState::default();
                if counted {
                    state.base_writes_under("h:");
                    state.base_writes_under(prefix);
                }
                let hint = |key: &str| Some(("h:".to_owned(), key.to_owned()));
                state.put_base(key, "1".into());
                state.put_base("h:a", "1".into());
                state.runtime.single_apply = hint("h:a");
                state.put_base(key, "2".into());
                state.drop_base(key);
                assert_eq!(state.runtime.single_apply, hint("h:a"));
                state.put_base("h:b", "2".into());
                assert!(state.runtime.single_apply.is_none());
                state.runtime.single_apply = hint("h:b");
                state.drop_base("h:a");
                assert_eq!(state.base_writes("h:"), if counted { 3 } else { 0 });
                assert!(state.runtime.single_apply.is_none());
            }
        }
    }

    #[test]
    fn batched_drops_match_dropping_one_by_one() {
        for (size, step) in [(0, 1), (12, 3), (200, 1), (200, 2), (200, 7), (200, 199)] {
            let (mut batched, mut single) = (state_of(size), state_of(size));
            let keys = keys_at(&batched, step);
            assert_eq!(batched.base_keys_with("h:"), single.base_keys_with("h:"));
            assert_eq!(batched.records_with("h:"), single.records_with("h:"));
            batched.drop_records(&keys);
            batched.drop_bases(&keys);
            for key in &keys {
                single.drop_record(key);
                single.drop_base(key);
            }
            assert_eq!(
                batched.to_value().to_string(),
                single.to_value().to_string()
            );
            assert_eq!(batched.base_keys_with("h:"), single.base_keys_with("h:"));
            assert_eq!(batched.records_with("h:"), single.records_with("h:"));
            assert_eq!(
                batched.base_writes_under("h:"),
                single.base_writes_under("h:")
            );
            assert_eq!(batched.take_touched(), single.take_touched());
        }
    }

    #[test]
    fn bench_clearing_a_large_scope() {
        if std::env::var_os("ARDIA_BULK_BENCH").is_none() {
            return;
        }
        for size in [12_500usize, 25_000, 50_000] {
            let mut batched = state_of(size);
            let keys: Vec<String> = batched.base.keys().cloned().collect();
            let mut single = state_of(size);
            let start = std::time::Instant::now();
            batched.drop_records(&keys);
            batched.drop_bases(&keys);
            let all = start.elapsed().as_secs_f64() * 1e3;
            let start = std::time::Instant::now();
            for key in &keys {
                single.drop_record(key);
                single.drop_base(key);
            }
            let each = start.elapsed().as_secs_f64() * 1e3;
            println!("drop {size}: one by one {each:.1} ms, batched {all:.1} ms");
        }
    }
}
