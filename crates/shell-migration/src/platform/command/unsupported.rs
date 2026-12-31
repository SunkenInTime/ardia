use serde_json::Value;
use shell_migration::Layout;

pub fn run(_layout: &Layout) -> Result<(Value, u8), &'static str> {
    Err("ardia-webui-migrate reads DPAPI and Credential Manager, so it runs on Windows only")
}

pub fn run_chromium(layout: &Layout) -> Result<(Value, u8), &'static str> {
    run(layout)
}
