use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Local,
    Sync,
    Config,
    Inferred,
}

impl Tx<'_> {
    pub(super) fn set_tab_layout(
        &mut self,
        window: Option<&WindowId>,
        layout: TabLayout,
    ) -> Result<(), ActionError> {
        if let Some(window) = window {
            self.edit_window(window, Topics::WINDOWS, |w| w.tab_layout = Some(layout))?;
        } else {
            self.update_settings(&SettingsPatch::new().set("tabLayout", layout), false);
        }
        Ok(())
    }

    pub(super) fn update_settings(&mut self, patch: &SettingsPatch, from_sync: bool) {
        self.write_settings(
            patch,
            if from_sync {
                Source::Sync
            } else {
                Source::Local
            },
        );
    }

    pub(super) fn apply_synced_settings(
        &mut self,
        patch: &SettingsPatch,
        choice_revisions: &[(String, u64)],
    ) -> Result<(), ActionError> {
        if choice_revisions
            .iter()
            .any(|(key, revision)| self.s.settings_meta.choice_revision(key) != *revision)
        {
            return Err(ActionError::Invalid(
                "a local settings choice changed during sync",
            ));
        }
        self.update_settings(patch, true);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_rechecks_edits_at_commit_and_keeps_coupled_settings_together() {
        let mut state = BrowserState::default();
        let ids = IdGen::with_launch("settings");
        let since = state.settings_edits.clone();
        let file = Action::ApplyConfigSettings {
            patch: SettingsPatch::new()
                .set("appearance", "dark")
                .set("pageFrameZeroInFullScreen", true)
                .set("tabLayout", "top"),
            since,
        };
        for hidden in [true, false] {
            state
                .apply(
                    Action::UpdateSettings {
                        patch: SettingsPatch::new()
                            .set("appearance", "light")
                            .set("pageFrameZeroWhenTabsHidden", hidden),
                        from_sync: false,
                    },
                    0,
                    &ids,
                )
                .unwrap();
        }
        state.apply(file, 0, &ids).unwrap();
        assert_eq!(state.settings.get("appearance").unwrap(), "light");
        assert!(!state.settings.page_frame_zero_when_tabs_hidden);
        assert_eq!(state.settings.tab_layout, TabLayout::Top);
    }
}
