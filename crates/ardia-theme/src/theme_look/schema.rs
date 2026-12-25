use serde_json::{Map, Value, json};

use super::{
    CHROME_PARTS, FONT_WEIGHTS, LIBRARIES, PINNED_GAPS, PINNED_HEIGHTS, PINNED_TO_LISTS, PLACES,
    RADII, ROW_GAPS, ROW_HEIGHTS, SCALE, SIDEBAR_WIDTHS, SPACE_TINTS, TYPE_SIZES, ThemeLook,
    WEIGHTS, size_range,
};

pub(crate) fn schema_number(value: f32) -> Value {
    let value: f64 = value.to_string().parse().unwrap_or_default();
    if value.fract() == 0.0 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

pub(crate) fn look_schema() -> Map<String, Value> {
    let stock = ThemeLook::default();
    let range = |(min, max): (f32, f32), default: Option<f32>| {
        let mut spec = json!({
            "type": "number",
            "minimum": schema_number(min),
            "maximum": schema_number(max),
        });
        if let Some(default) = default {
            spec["default"] = schema_number(default);
        }
        spec
    };
    let block = |properties: Map<String, Value>| json!({ "type": "object", "additionalProperties": false, "properties": properties });
    let family = json!({ "type": "string", "pattern": "^\\S(.{0,62}\\S)?$" });
    let mut mono = family.clone();
    mono["default"] = json!(stock.mono);
    let sizes: Map<String, Value> = TYPE_SIZES
        .iter()
        .map(|(name, size)| {
            let points = size.base_points();
            ((*name).to_owned(), range(size_range(points), Some(points)))
        })
        .collect();
    let choices: Vec<Value> = FONT_WEIGHTS
        .iter()
        .map(|weight| json!(weight))
        .chain(
            FONT_WEIGHTS
                .iter()
                .filter_map(|weight| weight.parse::<u16>().ok())
                .map(|weight| json!(weight)),
        )
        .collect();
    let weights: Map<String, Value> = WEIGHTS
        .iter()
        .map(|(name, weight)| {
            let spec = json!({ "enum": choices, "default": weight });
            ((*name).to_owned(), spec)
        })
        .collect();
    let radii: Map<String, Value> = RADII
        .iter()
        .map(|(name, radius, max)| ((*name).to_owned(), range((0.0, *max), Some(*radius))))
        .collect();
    let symbol = json!({ "type": "string", "pattern": "^[a-z0-9]+(\\.[a-z0-9]+)*$" });
    let mut out = Map::new();
    out.insert(
        "type".into(),
        json!({ "type": "object", "additionalProperties": false, "properties": {
            "family": family,
            "mono": mono,
            "scale": range(SCALE, Some(1.0)),
            "sizes": block(sizes),
            "weights": block(weights),
        } }),
    );
    out.insert(
        "metrics".into(),
        json!({ "type": "object", "additionalProperties": false, "properties": {
            "rowHeight": range(ROW_HEIGHTS, Some(stock.metrics.row_height)),
            "rowGap": range(ROW_GAPS, Some(stock.metrics.row_gap)),
            "pinnedHeight": range(PINNED_HEIGHTS, Some(stock.metrics.pinned_height)),
            "pinnedGap": range(PINNED_GAPS, Some(stock.metrics.pinned_gap)),
            "pinnedToList": range(PINNED_TO_LISTS, Some(stock.metrics.pinned_to_list)),
            "sidebarWidth": range(SIDEBAR_WIDTHS, None),
            "radius": block(radii),
        } }),
    );
    out.insert(
        "layout".into(),
        json!({ "type": "object", "additionalProperties": false, "properties": {
            "hide": {
                "type": "array",
                "items": { "type": "string", "enum": CHROME_PARTS },
                "default": [],
            },
            "addressField": { "type": "string", "enum": PLACES, "default": PLACES[0] },
            "newTab": { "type": "string", "enum": PLACES },
            "spaceTint": { "type": "string", "enum": SPACE_TINTS, "default": SPACE_TINTS[0] },
            "library": { "type": "string", "enum": LIBRARIES, "default": LIBRARIES[0] },
        } }),
    );
    out.insert(
        "icons".into(),
        json!({
            "type": "object",
            "propertyNames": symbol,
            "additionalProperties": symbol,
            "default": {},
        }),
    );
    out
}
