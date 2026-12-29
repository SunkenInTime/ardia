use serde_json::json;
use ui::settings::data::extensions_of;

#[test]
fn chromium_extension_location_and_metadata_matrix() {
    let cases = [
        (
            json!({"location": "FROM_STORE"}),
            "Version 1 · Chrome Web Store",
        ),
        (
            json!({"location": "UNPACKED", "fromWebStore": true}),
            "Version 1 · Unpacked",
        ),
        (
            json!({"location": "THIRD_PARTY", "fromWebStore": true}),
            "Version 1 · Chrome Web Store",
        ),
        (
            json!({"location": "INSTALLED_BY_DEFAULT", "fromWebStore": "true"}),
            "Version 1",
        ),
        (
            json!({"location": "UNKNOWN", "path": "/extensions/fixture"}),
            "Version 1",
        ),
        (
            json!({"path": "/extensions/fixture"}),
            "Version 1 · Unpacked",
        ),
        (json!({"path": ""}), "Version 1"),
        (json!({"path": 5, "fromWebStore": null}), "Version 1"),
    ];
    for (mut row, expected) in cases {
        row["id"] = json!("abcdefghijklmnopabcdefghijklmnop");
        row["version"] = json!("1");
        let info = extensions_of(&json!({"extensions": [row.clone()]}));
        assert_eq!(info.len(), 1, "{row}");
        assert_eq!(info[0].version_line(), expected, "{row}");
        assert_eq!(
            info[0].list_subtitle().contains("Developer"),
            expected.ends_with("Unpacked"),
            "{row}"
        );
    }
}
