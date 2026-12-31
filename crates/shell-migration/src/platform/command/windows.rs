use serde_json::Value;
use shell_migration::windows::{CredentialManager, Dpapi};
use shell_migration::{migrate, migrate_chromium, Faults, Layout};

fn test_faults() -> Faults {
    let marked = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join("Ardia.test-build")))
        .is_some_and(|marker| marker.is_file());
    let number = |name: &str| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|_| marked)
    };
    Faults {
        fail_at_commit: number("ARDIA_TEST_MIGRATION_STOP_AT_COMMIT"),
        fail_at_file: number("ARDIA_TEST_MIGRATION_STOP_AT_FILE"),
        free_space: number("ARDIA_TEST_MIGRATION_FREE_SPACE").map(|free| free as u64),
        crash_at_commit: None,
        crash_in_rollback_at: None,
    }
}

pub fn run(layout: &Layout) -> Result<(Value, u8), &'static str> {
    let report = migrate(layout, &Dpapi, &CredentialManager, &test_faults());
    Ok((report.to_json(), report.exit_code()))
}

pub fn run_chromium(layout: &Layout) -> Result<(Value, u8), &'static str> {
    let report = migrate_chromium(layout, &Dpapi, &test_faults());
    Ok((report.to_json(), report.exit_code()))
}
