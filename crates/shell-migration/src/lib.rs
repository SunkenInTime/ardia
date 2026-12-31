pub mod chromium;
pub mod cli;
pub mod credentials;
pub mod fsafe;
pub mod migrate;
pub mod names;
#[cfg_attr(unix, path = "platform/unix.rs")]
#[cfg_attr(windows, path = "platform/windows.rs")]
mod platform;
#[cfg(windows)]
pub mod windows;

pub use chromium::{
    migrate_chromium, return_chromium, return_chromium_again, ChromiumCounts, ChromiumReport,
    ChromiumStage,
};
pub use migrate::{migrate, Counts, Faults, Layout, Outcome, Report, Sealer, Stage, Vault};
