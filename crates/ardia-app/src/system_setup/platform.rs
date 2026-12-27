#[path = "background.rs"]
pub mod background;
use crate::platform::setup_driver as driver;

pub(crate) use driver::set_default_from_settings;
pub use driver::{PlatformSystem, desktop};

pub(crate) enum DefaultRequest<F = fn(&dyn Fn() -> bool) -> bool> {
    Failed,
    Started(Option<F>),
}
