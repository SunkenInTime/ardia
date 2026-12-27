mod cache;
#[cfg(test)]
mod cache_tests;
mod disk;
#[cfg(kani)]
mod proofs;
#[cfg(test)]
mod tests;
mod worker;

pub use cache::{SnapshotLimits, TabSnapshots};
pub use disk::{HEADER_LEN, SnapshotDisk, SnapshotFolder};

use crate::tabs::Tab;
use crate::windows::WindowKind;
use crate::{BrowserState, ProfileId, TabId};
use ardia_browsing_core::url::is_syncable_url;
use sha2::Digest;

pub const FOLDER: &str = "tab-snapshots";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageTrust {
    Ordinary,
    Sensitive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotPage {
    tab: TabId,
    profile: ProfileId,
    url: String,
}

impl SnapshotPage {
    pub fn of(tab: &Tab) -> Self {
        SnapshotPage {
            tab: tab.id.clone(),
            profile: tab.profile_id.clone(),
            url: tab.url.clone(),
        }
    }

    pub fn is_shown_by(&self, tab: &Tab) -> bool {
        self.tab == tab.id && self.profile == tab.profile_id && self.url == tab.url
    }

    pub fn may_be_kept(&self, state: &BrowserState, trust: PageTrust) -> bool {
        state
            .tab(self.tab.as_str())
            .is_some_and(|tab| self.is_shown_by(tab) && may_snapshot(state, tab, trust))
    }

    pub fn file_name(&self) -> String {
        let mut hash = sha2::Sha256::new();
        for part in [self.tab.as_str(), self.profile.as_str(), &self.url] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        let digest = hash.finalize();
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }
}

pub fn may_snapshot(state: &BrowserState, tab: &Tab, trust: PageTrust) -> bool {
    trust == PageTrust::Ordinary
        && !tab.is_incognito()
        && is_syncable_url(&tab.url)
        && state
            .window(tab.window_id.as_str())
            .is_some_and(|w| w.kind != WindowKind::Incognito && !w.profile_id.is_incognito())
}
