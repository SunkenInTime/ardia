use std::path::{Path, PathBuf};
pub use sync::keys::*;

pub use crate::platform::sync_keys::*;

#[cfg(all(test, not(windows)))]
mod windows;
#[cfg(all(test, not(windows)))]
pub use windows::SealedKeyStore;

pub fn uses_keychain(data_dir: &Path, scratch: bool) -> bool {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|home| !home.is_empty())
        .map(PathBuf::from);
    let default = crate::cli::default_data_dir(home.as_deref(), &|name| std::env::var(name).ok());
    !scratch && data_dir == default
}

pub struct ColdStartKeys {
    pub scratch: bool,
    #[cfg(test)]
    held: Option<crate::race_lab::held_key::Hold>,
}

impl ColdStartKeys {
    pub fn new(data_dir: &Path, scratch: bool) -> Self {
        #[cfg(not(test))]
        let _ = data_dir;
        Self {
            scratch,
            #[cfg(test)]
            held: crate::race_lab::held_key::take(data_dir),
        }
    }

    pub fn store(&mut self, data_dir: &Path) -> Box<dyn KeyStore> {
        let keys = store_for(data_dir, self.scratch);
        #[cfg(test)]
        let keys = crate::race_lab::held_key::holding(keys, self.held.take());
        keys
    }
}

#[cfg(test)]
mod tests;
