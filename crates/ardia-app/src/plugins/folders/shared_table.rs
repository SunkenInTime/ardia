use std::path::{Path, PathBuf};

use ardia_platform::OsKind;

use super::{config_dir_in, platform};

#[test]
fn the_app_picks_the_config_folder_of_the_table_it_shares_with_the_command() {
    let table: serde_json::Value = serde_json::from_str(include_str!("shared_table.json")).unwrap();
    let root = if cfg!(windows) { r"C:\root" } else { "/root" };
    let home = Path::new(root).join("home");
    let filled = |text: &str| {
        PathBuf::from(
            text.replace("{home}", home.to_str().unwrap())
                .replace("{root}", root),
        )
    };
    let mut seen = Vec::new();
    for case in table["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let expected = filled(case["folder"].as_str().unwrap());
        let system = match case["system"].as_str().unwrap() {
            "macos" => OsKind::Mac,
            "windows" => OsKind::Windows,
            "linux" => OsKind::Linux,
            other => panic!("{name}: no system called {other}"),
        };
        seen.push(system);
        let named = |variable: &str| case["env"][variable].as_str().map(filled);
        let config_home = platform::config_home_on(
            system,
            named("XDG_CONFIG_HOME").map(PathBuf::into_os_string),
        );
        let data = named("ARDIA_DATA_DIR");
        let found = config_dir_in(
            config_home.as_deref(),
            Some(&home),
            data.as_deref().unwrap_or(Path::new("unused")),
            data.is_some(),
        );
        assert_eq!(found, expected, "{name}");
    }
    assert!(OsKind::ALL.iter().all(|system| seen.contains(system)));
}
