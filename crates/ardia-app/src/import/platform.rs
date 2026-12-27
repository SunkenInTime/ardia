use std::path::Path;

use super::{Places, Platform};

pub(super) fn default_places(home: &Path) -> Places {
    Places::on(Platform::current(), home)
}

pub(super) fn home_variable() -> &'static str {
    match Platform::current() {
        Platform::Windows => "USERPROFILE",
        Platform::Mac | Platform::Linux => "HOME",
    }
}
