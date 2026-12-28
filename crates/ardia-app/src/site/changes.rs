use std::sync::{Arc, Weak};

use ardia_engine::{EngineProfileId, Services};
use ardia_ui::settings::data::SettingsQuery;
use serde_json::Value;

use crate::coordinator::{AppCoordinator, Bridge};
use crate::reconcile::chromium_profile_folder;

pub(crate) struct SiteChange(Weak<AppCoordinator>, #[expect(dead_code)] Option<Arc<()>>);

#[derive(Debug, Default)]
pub(crate) struct RunningClears(Vec<(String, Weak<()>)>);

impl RunningClears {
    fn begin(&mut self, folder: &str) -> Arc<()> {
        let running = Arc::new(());
        self.0.retain(|(_, clear)| clear.strong_count() > 0);
        self.0
            .push((chromium_profile_folder(folder), Arc::downgrade(&running)));
        running
    }

    fn any_in(&self, folder: &str) -> bool {
        let folder = chromium_profile_folder(folder);
        let mut clears = self.0.iter();
        clears.any(|(of, clear)| *of == folder && clear.strong_count() > 0)
    }
}

impl Bridge {
    pub(crate) fn unfinished_work(
        &self,
        engine_profile: EngineProfileId,
        folder: &str,
    ) -> Option<&'static str> {
        if self.blocker.is_busy(engine_profile) {
            Some("blocker")
        } else {
            let clearing = self.lifecycle.profiles.clears.any_in(folder);
            clearing.then_some("clearing")
        }
    }
}

impl Drop for SiteChange {
    fn drop(&mut self) {
        if let Some(me) = self.0.upgrade() {
            me.invalidate_autoplay();
        }
    }
}

impl SiteChange {
    pub(crate) async fn clear_icons(
        self,
        mut cleared: ardia_engine::EngineResult<Value>,
    ) -> ardia_engine::EngineResult<Value> {
        if !AppCoordinator::unlisted_icons_cleared(self.0.clone()).await
            && let Some(told) = cleared.as_mut().ok().and_then(Value::as_object_mut)
        {
            told.insert("storage".into(), false.into());
        }
        cleared
    }
}

impl AppCoordinator {
    pub(crate) fn begin_site_change(&self) -> SiteChange {
        self.invalidate_autoplay();
        SiteChange(self.weak(), None)
    }

    pub(crate) fn begin_clear_in(&self, folder: &str) -> SiteChange {
        self.invalidate_autoplay();
        let running = self.bridge.lock().lifecycle.profiles.clears.begin(folder);
        SiteChange(self.weak(), Some(running))
    }

    pub(crate) fn write_site_setting(
        &self,
        services: Services<'_, dyn ardia_engine::BrowserEngine>,
        origin: &str,
        setting: Option<(&str, &str)>,
    ) -> impl Future<Output = ardia_engine::EngineResult<Value>> + use<> {
        let change = self.begin_site_change();
        let reply = match setting {
            Some((kind, value)) => services.sites().set_setting(origin, kind, value),
            None => services.sites().reset(origin),
        };
        let saved = setting.map(|(kind, value)| (kind.to_owned(), value.to_owned()));
        let me = self.weak();
        let (dir, origin) = (services.profile_dir().to_owned(), origin.to_owned());
        async move {
            let result = reply.await;
            drop(change);
            if result.is_ok()
                && let Some(me) = me.upgrade()
            {
                let saved = saved.as_ref().map(|(kind, value)| (&**kind, &**value));
                me.refresh_webkit_answers(&dir, &origin, saved);
                me.site_settings_changed_in(&dir);
            }
            result
        }
    }

    fn site_settings_changed_in(&self, dir: &str) {
        self.recheck_settings_values(|query| match query {
            SettingsQuery::Site(profile, _) | SettingsQuery::SiteOrigins(profile) => {
                self.service_profile_dir(profile).as_deref() == Some(dir)
            }
            _ => false,
        });
    }

    pub(crate) async fn clear_site_of(
        &self,
        engine: Arc<dyn ardia_engine::BrowserEngine>,
        profile: &ardia_state::ProfileId,
        container: Option<&str>,
        dir: String,
        carry_profile: String,
        origin: &str,
    ) -> Option<Value> {
        let cleared = match container {
            Some(container) => {
                let engine_profile = self.engine_profile(profile)?;
                let change = self.begin_clear_in(&carry_profile);
                let cleared = engine
                    .clear_container(
                        engine_profile,
                        container,
                        &[
                            ardia_engine::BrowsingDataKind::SiteData,
                            ardia_engine::BrowsingDataKind::Cache,
                        ],
                        None,
                        Some(origin),
                    )
                    .await
                    .map(|()| serde_json::json!({ "storage": true }));
                change.clear_icons(cleared).await
            }
            None => self
                .clear_one_site(
                    engine,
                    dir,
                    carry_profile,
                    origin.to_owned(),
                    crate::webkit::site_data::SiteReach::OwnStorage,
                )
                .await
                .unwrap_or_else(|_| {
                    Err(ardia_engine::EngineError::failed(
                        "the site data clear didn't finish",
                    ))
                }),
        };
        cleared
            .map_err(|problem| log::warn!("site data for {origin} wasn't cleared: {problem}"))
            .ok()
    }
}
