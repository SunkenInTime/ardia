use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use ardia_state::commands::COMMANDS;
use ardia_state::settings::{COMMAND_BAR_START_MAX_TABS, RETIRED_SETTING_KEYS, Settings};
use ardia_state::shortcuts::{Platform, default_sources};
use parking_lot::Mutex;
use serde_json::{Map, Value, json};

use super::ConfigTheme;
use crate::config_settings::launch_action_problem;

const DATA_FOLDER: &str = "config-schema";
const PROFILE_SHORTCUT: &str = "^(switchProfile|newLittleArdia):[A-Za-z0-9_-]{1,64}$";

static FILES: LazyLock<[(&str, String); 2]> = LazyLock::new(|| {
    [
        ("config.schema.json", text(&config_schema())),
        (
            "theme.schema.json",
            text(&ardia_theme::theme_file::theme_schema()),
        ),
    ]
});

static WRITING: Mutex<()> = Mutex::new(());

fn text(schema: &Value) -> String {
    format!("{schema:#}\n")
}

fn setting_specs() -> Map<String, Value> {
    let defaults = Settings::default();
    let rows: Vec<Value> =
        serde_json::from_str(include_str!("../control_ops/setting_schemas.json"))
            .unwrap_or_default();
    let mut specs: Map<String, Value> = crate::plugins::defaults::CONFIG_SETTING_KEYS
        .iter()
        .filter_map(|key| {
            let row = rows.iter().find(|row| row["key"] == **key)?;
            let mut spec = row.get("schema")?.clone();
            spec["default"] = defaults.get(key)?;
            Some(((*key).to_owned(), spec))
        })
        .collect();
    if let Some(start) = specs.get_mut("commandBarStart") {
        start["properties"]["openTabs"]["properties"]["limit"]["maximum"] =
            json!(COMMAND_BAR_START_MAX_TABS);
    }
    if let Some(shortcuts) = specs.get_mut("shortcuts") {
        let commands: Vec<String> = default_sources(Platform::current(), &[])
            .into_iter()
            .map(|source| source.id)
            .collect();
        shortcuts["propertyNames"] =
            json!({ "anyOf": [{ "enum": commands }, { "pattern": PROFILE_SHORTCUT }] });
    }
    if let Some(actions) = specs.get_mut("launchActions") {
        actions["items"]["enum"] = json!(launch_actions());
    }
    for key in RETIRED_SETTING_KEYS {
        specs.entry(key).or_insert_with(|| json!({}));
    }
    specs
}

fn launch_actions() -> Vec<String> {
    COMMANDS
        .iter()
        .flat_map(|spec| {
            let id = spec.command.id();
            let variants = spec
                .variants
                .iter()
                .map(move |variant| format!("{id}:{}", variant.arg));
            std::iter::once(id.to_owned()).chain(variants)
        })
        .filter(|entry| launch_action_problem(entry).is_none())
        .collect()
}

fn config_schema() -> Value {
    json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": {
            "$schema": { "type": "string" },
            "theme": { "type": ["string", "null"] },
            "settings": {
                "type": "object",
                "additionalProperties": false,
                "properties": setting_specs(),
            },
        },
    })
}

fn put(folder: &Path, name: &str, contents: &str, replace: bool) -> std::io::Result<()> {
    let path = folder.join(name);
    if let Ok(found) = std::fs::symlink_metadata(&path)
        && (!replace
            || found.is_file()
                && std::fs::read(&path).is_ok_and(|bytes| bytes == contents.as_bytes()))
    {
        return Ok(());
    }
    std::fs::create_dir_all(folder)?;
    let staged = folder.join(format!(".{name}.{}.tmp", std::process::id()));
    match std::fs::remove_file(&staged) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let written = std::fs::File::create_new(&staged)
        .and_then(|mut file| file.write_all(contents.as_bytes()))
        .and_then(|()| std::fs::rename(&staged, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    written
}

impl ConfigTheme {
    pub(super) fn with_data_dir(mut self, dir: Option<PathBuf>) -> Self {
        self.data_dir = dir;
        self
    }

    pub(super) fn publish_schemas(&self, replace: bool) {
        let Some(data_dir) = self.data_dir.as_deref() else {
            return;
        };
        let mut folders = vec![data_dir.join(DATA_FOLDER)];
        if self.config_dir.is_dir() {
            folders.push(self.config_dir.clone());
            if let Some(command_line) = &self.cli_dir {
                folders.push(self.config_dir.join(DATA_FOLDER));
                if command_line.is_dir() {
                    folders.push(command_line.clone());
                }
            }
        }
        let _writing = WRITING.lock();
        for folder in folders {
            for (name, contents) in FILES.iter() {
                if let Err(error) = put(&folder, name, contents, replace) {
                    log::warn!(
                        "[config] couldn't write {}: {error}",
                        folder.join(name).display()
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: [&str; 2] = ["config.schema.json", "theme.schema.json"];

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .expect("folder")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    fn theme(root: &Path) -> ConfigTheme {
        ConfigTheme::new(root.join("ardia"), || {}).with_data_dir(Some(root.join("data")))
    }

    #[test]
    fn the_config_folder_is_never_created_and_its_other_files_stay_as_they_are() {
        let root = tempfile::tempdir().expect("root");
        let config = root.path().join("ardia");
        let theme = theme(root.path()).with_command_line_dir(Some(config.join("config")));
        for replace in [false, true] {
            theme.publish_schemas(replace);
            assert_eq!(names(root.path()), ["data"]);
            assert_eq!(names(&root.path().join("data")), [DATA_FOLDER]);
        }

        std::fs::create_dir_all(config.join("themes")).expect("themes");
        let own = ["config.json", "hooks.json", "themes/mine.json"];
        for name in own {
            std::fs::write(config.join(name), name).expect("own file");
        }
        for replace in [false, true] {
            theme.publish_schemas(replace);
            assert_eq!(
                names(&config),
                [
                    "config-schema",
                    "config.json",
                    "config.schema.json",
                    "hooks.json",
                    "theme.schema.json",
                    "themes"
                ],
                "the command's older folder isn't created either"
            );
            assert_eq!(names(&config.join(DATA_FOLDER)), BOTH);
            for name in own {
                let text = std::fs::read_to_string(config.join(name)).expect("own file");
                assert_eq!(text, name);
            }
        }
    }

    #[test]
    fn a_write_that_fails_leaves_nothing_behind_and_the_others_go_on() {
        let root = tempfile::tempdir().expect("root");
        let config = root.path().join("ardia");
        std::fs::create_dir_all(config.join("theme.schema.json/kept")).expect("blocked file");
        std::fs::create_dir_all(root.path().join("data")).expect("data");
        std::fs::write(root.path().join("data").join(DATA_FOLDER), "").expect("blocked folder");
        theme(root.path()).publish_schemas(true);
        assert_eq!(names(&config), BOTH);
        assert_eq!(names(&config.join("theme.schema.json")), ["kept"]);
        assert_eq!(names(&root.path().join("data")), [DATA_FOLDER]);
    }

    #[test]
    fn a_launch_reads_the_settings_before_it_waits_for_any_schema_write() {
        let _isolated = crate::config_theme::isolated_base_theme();
        let root = tempfile::tempdir().expect("root");
        let config = root.path().join("ardia");
        std::fs::create_dir_all(&config).expect("config");
        std::fs::write(config.join("config.json"), r#"{"settings":{}}"#).expect("config.json");
        let theme = theme(root.path());
        let (read, was_read) = std::sync::mpsc::channel();
        theme.on_settings(move |_| {
            let _ = read.send(());
            Vec::new()
        });
        let schema = config.join("config.schema.json");
        let (hold, is_held) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let schema = &schema;
            let holder = scope.spawn(move || {
                let blocked = WRITING.lock();
                hold.send(()).expect("the launch waits");
                let answer = was_read.recv_timeout(std::time::Duration::from_secs(30));
                let written = schema.exists();
                drop(blocked);
                (answer, written)
            });
            is_held.recv().expect("held");
            crate::config_theme::read_at_launch(&theme, &std::sync::Weak::new());
            assert_eq!(
                holder.join().expect("holder"),
                (Ok(()), false),
                "the launch waited for a schema write"
            );
        });
        assert!(schema.is_file());
    }
}
