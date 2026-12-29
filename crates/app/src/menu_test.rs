use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use ui::NativeMenuItem;

pub const APP_MENU_TEST_KEY: &str = "appMenu";
pub const MENU_FILE: &str = "menu.json";

pub fn test_file(scratch: bool, data_dir: Option<&Path>, test: Option<&str>) -> Option<PathBuf> {
    let test_instance = scratch && !crate::control_peer::signed_for_distribution();
    let wanted = test
        .filter(|_| test_instance)
        .and_then(|text| crate::control_peer::test_value(text, APP_MENU_TEST_KEY))?;
    crate::control_peer::truthy(&wanted).then(|| data_dir.map(|dir| dir.join(MENU_FILE)))?
}

pub const APP_DIALOG_TEST_KEY: &str = "appDialog";
pub const DIALOG_FILE: &str = "dialog.json";

pub fn dialog_test_file(
    scratch: bool,
    data_dir: Option<&Path>,
    test: Option<&str>,
) -> Option<PathBuf> {
    let test_instance = scratch && !crate::control_peer::signed_for_distribution();
    let wanted = test
        .filter(|_| test_instance)
        .and_then(|text| crate::control_peer::test_value(text, APP_DIALOG_TEST_KEY))?;
    crate::control_peer::truthy(&wanted).then(|| data_dir.map(|dir| dir.join(DIALOG_FILE)))?
}

pub fn prompt_answer(prompt: &ui::TextPrompt, file: &Path) -> Option<String> {
    let dump = json!({
        "kind": "prompt",
        "title": prompt.title,
        "message": prompt.message,
        "value": prompt.value,
        "placeholder": prompt.placeholder,
        "confirmTitle": prompt.confirm,
    });
    if let Ok(bytes) = serde_json::to_vec_pretty(&dump) {
        let staged = file.with_extension("json.tmp");
        if std::fs::write(&staged, bytes).is_ok() {
            let _ = std::fs::rename(&staged, file);
        }
    }
    let mut pick_name = file.as_os_str().to_owned();
    pick_name.push(".pick");
    let pick_file = PathBuf::from(pick_name);
    let pick = std::fs::read_to_string(&pick_file).ok();
    let _ = std::fs::remove_file(&pick_file);
    pick.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty())
}

pub fn confirm_answer(question: &ui::Confirmation, file: &Path) -> bool {
    confirm_answer_titled(question, "Cancel", file)
}

pub fn confirm_answer_titled(question: &ui::Confirmation, cancel: &str, file: &Path) -> bool {
    let dump = json!({
        "kind": "confirm",
        "title": question.title,
        "message": question.message,
        "confirmTitle": question.confirm,
        "cancelTitle": cancel,
        "destructive": question.destructive,
    });
    if let Ok(bytes) = serde_json::to_vec_pretty(&dump) {
        let staged = file.with_extension("json.tmp");
        if std::fs::write(&staged, bytes).is_ok() {
            let _ = std::fs::rename(&staged, file);
        }
    }
    let mut pick_name = file.as_os_str().to_owned();
    pick_name.push(".pick");
    let pick_file = PathBuf::from(pick_name);
    let pick = std::fs::read_to_string(&pick_file).ok();
    let _ = std::fs::remove_file(&pick_file);
    pick.is_some_and(|p| p.trim() == "confirm")
}

pub fn item_json(item: &NativeMenuItem) -> Value {
    if item.separator {
        return json!({ "separator": true });
    }
    let mut out = Map::new();
    out.insert("id".into(), json!(item.id));
    out.insert("title".into(), json!(item.title));
    if let Some(symbol) = &item.symbol {
        out.insert("symbol".into(), json!(symbol));
    }
    if let Some(rgb) = item.swatch {
        out.insert("swatch".into(), json!(format!("#{rgb:06X}")));
    }
    out.insert("key".into(), json!(item.key));
    out.insert("modifiers".into(), json!(item.modifiers));
    out.insert("enabled".into(), json!(item.enabled));
    out.insert("checked".into(), json!(item.checked));
    out.insert("alternate".into(), json!(item.alternate));
    if !item.children.is_empty() {
        out.insert(
            "children".into(),
            Value::Array(item.children.iter().map(item_json).collect()),
        );
    }
    Value::Object(out)
}

pub fn enabled_ids(items: &[NativeMenuItem]) -> HashSet<String> {
    let mut ids = HashSet::new();
    for item in items.iter().filter(|i| i.enabled && !i.separator) {
        if item.children.is_empty() {
            ids.insert(item.id.clone());
        } else {
            ids.extend(enabled_ids(&item.children));
        }
    }
    ids
}

pub fn answer(items: &[NativeMenuItem], file: &Path) -> Option<String> {
    let dump = Value::Array(items.iter().map(item_json).collect());
    match serde_json::to_vec_pretty(&dump) {
        Ok(bytes) => {
            let staged = file.with_extension("json.tmp");
            if std::fs::write(&staged, bytes).is_ok() {
                let _ = std::fs::rename(&staged, file);
            }
        }
        Err(error) => log::warn!("menu test dump failed: {error}"),
    }
    let mut pick_name = file.as_os_str().to_owned();
    pick_name.push(".pick");
    let pick_file = PathBuf::from(pick_name);
    let pick = std::fs::read_to_string(&pick_file).ok();
    let _ = std::fs::remove_file(&pick_file);
    let pick = pick?.trim().to_owned();
    enabled_ids(items).contains(&pick).then_some(pick)
}

pub const PAGE_MENU_TEST_KEY: &str = "contextMenu";
pub const PAGE_MENU_FILE: &str = "context-menu.json";

pub fn page_menu_test_file(
    scratch: bool,
    data_dir: Option<&Path>,
    test: Option<&str>,
) -> Option<PathBuf> {
    let test_instance = scratch && !crate::control_peer::signed_for_distribution();
    let wanted = test
        .filter(|_| test_instance)
        .and_then(|text| crate::control_peer::test_value(text, PAGE_MENU_TEST_KEY))?;
    crate::control_peer::truthy(&wanted).then(|| data_dir.map(|dir| dir.join(PAGE_MENU_FILE)))?
}

pub fn page_menu_title(label: &str) -> String {
    label.replace('&', "")
}

pub fn find_page_menu_item(items: &[Value], label: &str) -> Option<(Value, Vec<usize>)> {
    for (index, item) in items.iter().enumerate() {
        let title = item
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if page_menu_title(title) == label {
            let command = item.get("id").filter(|id| id.is_number())?.clone();
            return Some((command, vec![index]));
        }
        if let Some(children) = item.get("submenu").and_then(Value::as_array)
            && let Some((command, mut path)) = find_page_menu_item(children, label)
        {
            path.insert(0, index);
            return Some((command, path));
        }
    }
    None
}

pub fn page_menu_answer(menu: &Value, file: &Path) -> Option<(Value, String)> {
    let items = menu
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let dump = json!({
        "url": menu.get("url").cloned().unwrap_or(Value::Null),
        "link": menu.get("link").cloned().unwrap_or(Value::Null),
        "items": items,
    });
    if let Ok(bytes) = serde_json::to_vec_pretty(&dump) {
        let staged = file.with_extension("json.tmp");
        if std::fs::write(&staged, bytes).is_ok() {
            let _ = std::fs::rename(&staged, file);
        }
    }
    let mut pick_name = file.as_os_str().to_owned();
    pick_name.push(".pick");
    let pick_file = PathBuf::from(pick_name);
    let pick = std::fs::read_to_string(&pick_file).ok();
    let _ = std::fs::remove_file(&pick_file);
    let pick = pick?.trim().to_owned();
    let mut parts = pick.split('\t');
    let label = parts.next().unwrap_or_default().to_owned();
    let flags = parts
        .next()
        .and_then(|flags| flags.trim().parse::<i64>().ok())
        .unwrap_or(0);
    let (command, path) = find_page_menu_item(&items, &label)?;
    Some((
        json!({ "command": command, "path": path, "flags": flags }),
        label,
    ))
}

pub fn describe(items: &[NativeMenuItem]) -> String {
    items
        .iter()
        .filter(|item| !item.separator && !item.title.is_empty())
        .map(|item| item.title.as_str())
        .collect::<Vec<_>>()
        .join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_menu_pick_names_the_item_by_its_label_in_submenus_too() {
        let items = vec![
            json!({"id": 3, "label": "&Back"}),
            json!({"id": 0, "label": "uBlock", "submenu": [
                {"id": 51001, "label": "Hide Element\u{2026}"}
            ]}),
        ];
        assert_eq!(
            find_page_menu_item(&items, "Back"),
            Some((json!(3), vec![0]))
        );
        assert_eq!(
            find_page_menu_item(&items, "Hide Element\u{2026}"),
            Some((json!(51001), vec![1, 0]))
        );
        assert_eq!(find_page_menu_item(&items, "Missing"), None);
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join(PAGE_MENU_FILE);
        let menu = json!({"items": items, "url": "https://a.example/", "link": ""});
        assert_eq!(page_menu_answer(&menu, &file), None, "no pick, no choice");
        assert!(file.exists(), "the menu is written for the test to read");
        std::fs::write(
            dir.path().join("context-menu.json.pick"),
            "Hide Element\u{2026}\t0\n",
        )
        .expect("pick");
        let (picked, label) = page_menu_answer(&menu, &file).expect("picked");
        assert_eq!(label, "Hide Element\u{2026}");
        assert_eq!(picked["command"], 51001);
        assert_eq!(picked["path"], json!([1, 0]));
        assert!(!dir.path().join("context-menu.json.pick").exists());
    }

    fn menu() -> Vec<NativeMenuItem> {
        vec![
            NativeMenuItem::new("copy", "Copy Link", "link")
                .key_equivalent("c", &["shift", "command"]),
            NativeMenuItem::new("copyMd", "Copy Link as Markdown", "link")
                .key_equivalent("c", &["option", "shift", "command"])
                .alternate(),
            NativeMenuItem::separator(),
            NativeMenuItem::new("closeTabs", "Close Tabs", "xmark.square").children(vec![
                NativeMenuItem::new("closeOthers", "Close Other Tabs", "").enabled(false),
                NativeMenuItem::new("closeBelow", "Close Tabs Below", ""),
            ]),
        ]
    }

    #[test]
    fn the_dump_matches_the_old_menu_json_shape() {
        let dumped = item_json(&menu()[0]);
        assert_eq!(dumped["id"], "copy");
        assert_eq!(dumped["symbol"], "link");
        assert_eq!(dumped["key"], "c");
        assert_eq!(dumped["modifiers"], json!(["shift", "command"]));
        assert_eq!(item_json(&menu()[2]), json!({ "separator": true }));
        assert_eq!(item_json(&menu()[3])["children"][1]["id"], "closeBelow");
    }

    #[test]
    fn a_pick_file_chooses_an_enabled_leaf_once_and_is_consumed() {
        let dir = std::env::temp_dir().join(format!("ardia-menu-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(MENU_FILE);
        let pick = dir.join("menu.json.pick");
        std::fs::write(&pick, "closeBelow\n").unwrap();
        assert_eq!(answer(&menu(), &file).as_deref(), Some("closeBelow"));
        assert!(!pick.exists());
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .contains("Copy Link as Markdown")
        );
        assert_eq!(answer(&menu(), &file), None);
        std::fs::write(&pick, "closeOthers").unwrap();
        assert_eq!(answer(&menu(), &file), None);
        std::fs::write(&pick, "closeTabs").unwrap();
        assert_eq!(answer(&menu(), &file), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_scratch_test_instances_with_the_flag_use_the_file() {
        let dir = Path::new("/tmp/ardia-scratch");
        let signed = crate::control_peer::signed_for_distribution();
        assert_eq!(
            test_file(true, Some(dir), Some("appMenu")),
            (!signed).then(|| dir.join(MENU_FILE))
        );
        assert_eq!(test_file(false, Some(dir), Some("appMenu")), None);
        assert_eq!(test_file(true, Some(dir), Some("contextMenu")), None);
        assert_eq!(test_file(true, Some(dir), Some("appMenu=0")), None);
        assert_eq!(test_file(true, None, Some("appMenu")), None);
    }

    #[test]
    fn the_background_log_lists_titles_without_separators() {
        assert_eq!(
            describe(&menu()),
            "Copy Link | Copy Link as Markdown | Close Tabs"
        );
    }

    #[test]
    fn a_prompt_dumps_its_fields_and_takes_the_typed_answer_once() {
        let dir = std::env::temp_dir().join(format!("ardia-prompt-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(DIALOG_FILE);
        let prompt = ui::TextPrompt {
            title: "Edit Pinned Page".into(),
            message: String::new(),
            value: "https://a.com/".into(),
            placeholder: "Enter Pinned URL".into(),
            confirm: "Save".into(),
        };
        std::fs::write(dir.join("dialog.json.pick"), "b.com\n").unwrap();
        assert_eq!(prompt_answer(&prompt, &file).as_deref(), Some("b.com"));
        let dumped: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(dumped["kind"], "prompt");
        assert_eq!(dumped["confirmTitle"], "Save");
        assert_eq!(prompt_answer(&prompt, &file), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_confirm_dumps_its_question_and_takes_the_picked_button_once() {
        let dir = std::env::temp_dir().join(format!("ardia-confirm-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(DIALOG_FILE);
        let question = ui::Confirmation {
            title: "Recreate Sync Folder?".into(),
            message: "Ardia will create a new sync folder.".into(),
            confirm: "Recreate Folder".into(),
            destructive: false,
        };
        std::fs::write(dir.join("dialog.json.pick"), "confirm\n").unwrap();
        assert!(confirm_answer(&question, &file));
        let dumped: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(dumped["kind"], "confirm");
        assert_eq!(dumped["title"], "Recreate Sync Folder?");
        assert_eq!(dumped["confirmTitle"], "Recreate Folder");
        assert!(!confirm_answer(&question, &file), "no pick left: Cancel");
        std::fs::write(dir.join("dialog.json.pick"), "cancel").unwrap();
        assert!(!confirm_answer(&question, &file));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
