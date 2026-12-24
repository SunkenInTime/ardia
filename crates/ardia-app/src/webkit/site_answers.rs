use ardia_engine::services::Services;
use ardia_state::ProfileId;
pub use ardia_webkit::site_answers::*;
use serde_json::Value;

use super::host::READS_SIGN_INS_WITHOUT_A_PAGE;
use super::site_settings;
use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn webkit_engine_profile_dir(&self, engine_profile: &str) -> Option<String> {
        self.service_profile_dir(&self.webkit_profile_id(engine_profile)?)
    }

    pub(crate) fn with_webkit_profile_dir(
        &self,
        engine_profile: &str,
        then: impl FnOnce(&AppCoordinator, Option<String>) + 'static,
    ) {
        if let Some(dir) = self.webkit_engine_profile_dir(engine_profile) {
            return then(self, Some(dir));
        }
        let profile = READS_SIGN_INS_WITHOUT_A_PAGE
            .then(|| self.webkit_profile_id(engine_profile))
            .flatten();
        let Some(profile) = profile else {
            return then(self, None);
        };
        let (answer, dir) = futures::channel::oneshot::channel();
        self.with_service_profile(&profile, move |_, dir| {
            let _ = answer.send(dir);
        });
        let me = self.weak();
        self.spawn(async move {
            let dir = dir.await.ok().flatten();
            if let Some(me) = me.upgrade() {
                then(&me, dir);
            }
        });
    }

    fn webkit_profile_id(&self, engine_profile: &str) -> Option<ProfileId> {
        let state = self.store().snapshot();
        state
            .profiles
            .keys()
            .find(|id| state.engine_profile(id) == engine_profile)
            .cloned()
            .or_else(|| {
                engine_profile
                    .is_empty()
                    .then(|| ProfileId::from(ardia_state::ids::DEFAULT_PROFILE_ID))
            })
    }

    pub(crate) fn load_webkit_answers(
        &self,
        profile: &str,
        origin: &str,
        then: impl FnOnce(&AppCoordinator) + 'static,
    ) {
        if site_settings::is_private(profile) {
            then(self);
            return;
        }
        let owner = profile.to_owned();
        let origin = origin.to_owned();
        self.with_webkit_profile_dir(profile, move |app, dir| {
            let (Some(engine), Some(dir)) = (app.engine(), dir) else {
                log::debug!("WebKit site answers for {origin} have no Chromium profile to read");
                return then(app);
            };
            let reply = Services::new(engine.as_ref(), &dir)
                .sites()
                .settings(&origin);
            let me = app.weak();
            app.spawn(async move {
                match reply.await {
                    Ok(rules) => {
                        note_rules(&owner, &origin, &rules);
                        site_settings::remember_policy(&owner, &origin, &rules);
                    }
                    Err(problem) => log::debug!("WebKit site answers didn't load: {problem}"),
                }
                if let Some(me) = me.upgrade() {
                    then(&me);
                }
            });
        });
    }

    pub(crate) fn prime_webkit_answers(&self, profile: &str) {
        if site_settings::is_private(profile) {
            return;
        }
        let profile = profile.to_owned();
        self.with_webkit_profile_dir(&profile.clone(), move |app, dir| {
            let (Some(engine), Some(dir)) = (app.engine(), dir) else {
                return;
            };
            let reply = Services::new(engine.as_ref(), &dir).sites().origins();
            let me = app.weak();
            app.spawn(async move {
                let Ok(value) = reply.await else {
                    return;
                };
                let Some(me) = me.upgrade() else {
                    return;
                };
                let mut seen = std::collections::HashSet::new();
                for origin in site_settings::origins_from(&value)
                    .into_iter()
                    .filter_map(|origin| site_settings::origin_of(&origin))
                {
                    if seen.insert(origin.clone()) {
                        let profile_name = profile.clone();
                        let announced = origin.clone();
                        me.load_webkit_answers(&profile, &origin, move |c| {
                            c.webkit_answers_changed(&profile_name, &announced)
                        });
                    }
                }
            });
        });
    }

    pub(crate) fn set_webkit_answer(
        &self,
        profile: &str,
        origin: &str,
        kind: &str,
        answer: Option<bool>,
    ) {
        note(profile, origin, kind, answer);
        self.webkit_answers_changed(profile, origin);
        if site_settings::is_private(profile) {
            self.invalidate_autoplay();
            return;
        }
        let value = match answer {
            Some(true) => "allow",
            Some(false) => "block",
            None => "default",
        };
        let (origin, kind) = (origin.to_owned(), kind.to_owned());
        self.with_webkit_profile_dir(profile, move |app, dir| {
            let (Some(engine), Some(dir)) = (app.engine(), dir) else {
                return;
            };
            let reply = app.write_site_setting(
                Services::new(engine.as_ref(), &dir),
                &origin,
                Some((&kind, value)),
            );
            app.spawn(async move {
                if let Err(problem) = reply.await {
                    log::warn!("the WebKit site choice wasn't saved: {problem}");
                }
            });
        });
    }

    pub(crate) fn note_webkit_answers_for(&self, profile: &str, origin: &str, rules: &Value) {
        note_rules(profile, origin, rules);
        self.webkit_answers_changed(profile, origin);
    }

    pub(crate) fn webkit_answers_changed(&self, profile: &str, origin: &str) {
        super::notification_workers::announce_policy(profile, origin);
    }
}
