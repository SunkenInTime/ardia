use std::sync::Arc;

use super::BrowserState;

impl BrowserState {
    pub fn same_apart_from_library(&self, other: &BrowserState) -> bool {
        self.same_apart_from(other, false, false, false)
    }

    pub fn same_apart_from_library_and_tabs(&self, other: &BrowserState) -> bool {
        self.same_apart_from(other, true, false, false)
    }

    pub fn same_apart_from_library_and_windows(&self, other: &BrowserState) -> bool {
        self.same_apart_from(other, false, true, false)
    }

    pub fn same_apart_from_library_tabs_windows_and_deselected(
        &self,
        other: &BrowserState,
    ) -> bool {
        self.same_apart_from(other, true, true, true)
    }

    pub fn tabs_differ_only_in_page_details(&self, other: &BrowserState) -> bool {
        self.tabs.len() == other.tabs.len()
            && other.tabs.changed_ids(&self.tabs).iter().all(|id| {
                self.tabs
                    .get(id)
                    .zip(other.tabs.get(id))
                    .is_some_and(|(before, next)| before.differs_only_in_page_details(next))
            })
    }

    fn same_apart_from(
        &self,
        other: &Self,
        any_tabs: bool,
        any_windows: bool,
        any_deselected: bool,
    ) -> bool {
        let BrowserState {
            profiles,
            profile_order,
            windows,
            window_order,
            focus_order,
            tabs,
            groups,
            splits,
            closed,
            settings,
            settings_meta,
            settings_edits: _,
            last_profile_id,
            downloads: _,
            history: _,
            bookmarks,
            typed_redirects: _,
            air_traffic: _,
            cleared,
            private_site_mutes,
            persisted,
            deselected,
            lookups: _,
            frozen_count: _,
            last_tab_keeps_window,
        } = self;
        Arc::ptr_eq(profiles, &other.profiles)
            && Arc::ptr_eq(profile_order, &other.profile_order)
            && (any_windows || Arc::ptr_eq(windows, &other.windows))
            && Arc::ptr_eq(window_order, &other.window_order)
            && Arc::ptr_eq(focus_order, &other.focus_order)
            && (any_tabs || Arc::ptr_eq(tabs, &other.tabs))
            && Arc::ptr_eq(groups, &other.groups)
            && Arc::ptr_eq(splits, &other.splits)
            && Arc::ptr_eq(closed, &other.closed)
            && Arc::ptr_eq(settings, &other.settings)
            && Arc::ptr_eq(settings_meta, &other.settings_meta)
            && *last_profile_id == other.last_profile_id
            && Arc::ptr_eq(bookmarks, &other.bookmarks)
            && Arc::ptr_eq(cleared, &other.cleared)
            && Arc::ptr_eq(private_site_mutes, &other.private_site_mutes)
            && Arc::ptr_eq(persisted, &other.persisted)
            && (any_deselected || Arc::ptr_eq(deselected, &other.deselected))
            && *last_tab_keeps_window == other.last_tab_keeps_window
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Change = (&'static str, fn(&mut BrowserState));

    const EVERY_CHANGE: &[Change] = &[
        ("nothing", |_| ()),
        ("profiles", |s| s.profiles = Arc::default()),
        ("profile_order", |s| s.profile_order = Arc::default()),
        ("windows", |s| s.windows = Arc::default()),
        ("window_order", |s| s.window_order = Arc::default()),
        ("focus_order", |s| s.focus_order = Arc::default()),
        ("tabs", |s| s.tabs = Arc::default()),
        ("groups", |s| s.groups = Arc::default()),
        ("splits", |s| s.splits = Arc::default()),
        ("closed", |s| s.closed = Arc::default()),
        ("settings", |s| s.settings = Arc::default()),
        ("settings_meta", |s| s.settings_meta = Arc::default()),
        ("downloads", |s| s.downloads = Arc::default()),
        ("history", |s| s.history = Arc::default()),
        ("bookmarks", |s| s.bookmarks = Arc::default()),
        ("typed_redirects", |s| s.typed_redirects = Arc::default()),
        ("air_traffic", |s| s.air_traffic = Arc::default()),
        ("cleared", |s| s.cleared = Arc::default()),
        ("private_site_mutes", |s| {
            s.private_site_mutes = Arc::default()
        }),
        ("persisted", |s| s.persisted = Arc::default()),
        ("deselected", |s| s.deselected = Arc::default()),
        ("last_profile_id", |s| {
            s.last_profile_id = Some(crate::ids::ProfileId::new("p"));
        }),
        ("last_tab_keeps_window", |s| {
            s.last_tab_keeps_window = !s.last_tab_keeps_window;
        }),
    ];

    #[test]
    fn ignoring_windows_and_deselected_matches_putting_them_back_for_every_pair() {
        let before = BrowserState::default();
        for (first, change) in EVERY_CHANGE {
            for (second, change_too) in EVERY_CHANGE {
                let mut after = before.clone();
                change(&mut after);
                change_too(&mut after);
                let mut put_back = after.clone();
                put_back.windows = Arc::clone(&before.windows);
                put_back.deselected = Arc::clone(&before.deselected);
                assert_eq!(
                    before.same_apart_from_library_tabs_windows_and_deselected(&after),
                    before.same_apart_from_library_and_tabs(&put_back),
                    "{first} and {second}"
                );
            }
        }
    }

    #[test]
    fn only_the_skipped_fields_may_change() {
        let before = BrowserState::default();
        let skipped: Vec<&str> = EVERY_CHANGE
            .iter()
            .filter(|(_, change)| {
                let mut after = before.clone();
                change(&mut after);
                before.same_apart_from_library_tabs_windows_and_deselected(&after)
            })
            .map(|(name, _)| *name)
            .collect();
        assert_eq!(
            skipped,
            [
                "nothing",
                "windows",
                "tabs",
                "downloads",
                "history",
                "typed_redirects",
                "air_traffic",
                "deselected",
            ]
        );
    }
}
