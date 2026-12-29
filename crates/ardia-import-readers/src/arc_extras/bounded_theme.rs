use serde_json::{Map, Value};

use super::MAX_THEME_JSON;

const MAX_THEME_DEPTH: usize = 12;
const MAX_THEME_ARRAY: usize = 4;
const MAX_THEME_KEYS: usize = 32;
const MAX_THEME_STRING: usize = 256;
const MAX_THEME_NODES: i64 = 2_048;

struct Budget {
    nodes: i64,
    bytes: i64,
}

impl Budget {
    fn spend(&mut self, nodes: i64, bytes: i64) -> bool {
        self.nodes -= nodes;
        self.bytes -= bytes;
        self.nodes >= 0 && self.bytes >= 0
    }
}

fn bounded_value(value: &Value, depth: usize, budget: &mut Budget) -> Option<Value> {
    if depth >= MAX_THEME_DEPTH || !budget.spend(1, 8) {
        return None;
    }
    match value {
        Value::Object(d) => {
            if d.len() > MAX_THEME_KEYS {
                return None;
            }
            let mut keys: Vec<&String> = d.keys().collect();
            keys.sort();
            let mut out = Map::new();
            for key in keys {
                if key.len() > MAX_THEME_STRING || !budget.spend(0, key.len() as i64) {
                    return None;
                }
                if let Some(v) = bounded_value(&d[key], depth + 1, budget) {
                    out.insert(key.clone(), v);
                }
                if budget.nodes < 0 || budget.bytes < 0 {
                    return None;
                }
            }
            Some(Value::Object(out))
        }
        Value::Array(a) => {
            let mut out = Vec::new();
            for item in a.iter().take(MAX_THEME_ARRAY) {
                if let Some(v) = bounded_value(item, depth + 1, budget) {
                    out.push(v);
                }
                if budget.nodes < 0 || budget.bytes < 0 {
                    return None;
                }
            }
            Some(Value::Array(out))
        }
        Value::String(s) => {
            let mut cut = s.len().min(MAX_THEME_STRING);
            while !s.is_char_boundary(cut) {
                cut -= 1;
            }
            budget
                .spend(0, cut as i64)
                .then(|| Value::String(s[..cut].to_owned()))
        }
        Value::Number(_) | Value::Bool(_) => Some(value.clone()),
        Value::Null => None,
    }
}

pub fn bounded_theme(value: Option<&Value>) -> Option<String> {
    let mut budget = Budget {
        nodes: MAX_THEME_NODES,
        bytes: MAX_THEME_JSON as i64,
    };
    let out = bounded_value(value?, 0, &mut budget)?;
    if budget.nodes < 0 || budget.bytes < 0 {
        return None;
    }
    let text = serde_json::to_string(&out).ok()?;
    (text.len() <= MAX_THEME_JSON).then_some(text)
}
