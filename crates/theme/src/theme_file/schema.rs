use serde_json::{Map, Value, json};

use super::{ROLE_NAMES, Slot, css_color, slot};
use crate::theme_look::{look_schema, schema_number};
use crate::tokens;

const COLOR_PATTERN: &str = r"^(?:#[0-9A-Fa-f]{3}|#[0-9A-Fa-f]{6}|#[0-9A-Fa-f]{8}|rgb\(\s*(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\s*,\s*(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\s*,\s*(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\s*\)|rgba\(\s*(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\s*,\s*(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\s*,\s*(?:25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])\s*,\s*(?:0|1|0?\.[0-9]+|1\.0+)\s*\))$";

pub fn theme_schema() -> Value {
    let number = schema_number;
    let mode = |dark: bool| {
        let mut roles = *tokens::roles(dark);
        let mut properties = Map::new();
        for name in ROLE_NAMES {
            let spec = match slot(&mut roles, name) {
                Some(Slot::Color(color)) => json!({
                    "type": "string",
                    "pattern": COLOR_PATTERN,
                    "default": css_color(*color),
                }),
                Some(Slot::Pair(pair)) => json!({
                    "type": "array",
                    "items": { "type": "string", "pattern": COLOR_PATTERN },
                    "minItems": 2,
                    "maxItems": 2,
                    "default": [css_color(pair[0]), css_color(pair[1])],
                }),
                Some(Slot::Number(value, min, max)) => json!({
                    "type": "number",
                    "minimum": number(min),
                    "maximum": number(max),
                    "default": number(*value),
                }),
                None => continue,
            };
            properties.insert((*name).to_owned(), spec);
        }
        json!({ "type": "object", "additionalProperties": false, "properties": properties })
    };
    let mut properties = Map::new();
    properties.insert("$schema".into(), json!({ "type": "string" }));
    properties.insert("dark".into(), mode(true));
    properties.insert("light".into(), mode(false));
    properties.extend(look_schema());
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "additionalProperties": false,
        "properties": properties,
    })
}
