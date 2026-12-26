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

    pub(crate) fn refresh_webkit_answers(
        &self,
        dir: &str,
        origin: &str,
        saved: Option<(&str, &str)>,
    ) {
        let Some(origin) = site_settings::origin_of(origin).filter(|_| self.offers_webkit()) else {
            return;
        };
        let state = self.store().snapshot();
        let profiles = state
            .profiles
            .keys()
            .filter(|id| self.service_profile_dir(id).as_deref() == Some(dir))
            .map(|id| state.engine_profile(id));
        for profile in profiles {
            note_saved(&profile, &origin, saved);
            let (name, site) = (profile.clone(), origin.clone());
            self.load_webkit_answers(&profile, &origin, move |c| {
                c.webkit_answers_changed(&name, &site)
            });
        }
    }

    pub(crate) fn note_webkit_answers_for(&self, profile: &str, origin: &str, rules: &Value) {
        note_rules(profile, origin, rules);
        self.webkit_answers_changed(profile, origin);
    }

    pub(crate) fn webkit_answers_changed(&self, profile: &str, origin: &str) {
        super::notification_workers::announce_policy(profile, origin);
        self.tell_webkit_pages_their_notification_permission(profile, origin);
    }

    fn tell_webkit_pages_their_notification_permission(&self, profile: &str, origin: &str) {
        let value = match answer(profile, origin, NOTIFICATIONS) {
            Some(true) => "granted",
            Some(false) => "denied",
            None => "default",
        };
        for tab in self.webkit_tabs_on(profile, origin) {
            log::debug!("{tab} hears notification permission {value} for {origin}");
            self.webkit_notify_reply(
                &tab,
                serde_json::json!({ "type": "permission", "origin": origin, "value": value }),
            );
        }
    }

    pub(crate) fn webkit_tabs_on(&self, profile: &str, origin: &str) -> Vec<ardia_state::TabId> {
        let state = self.store().snapshot();
        state
            .tabs
            .values()
            .filter(|tab| state.engine_profile(&tab.profile_id) == profile)
            .map(|tab| tab.id.clone())
            .filter(|tab| self.webkit_page_site(tab).as_deref() == Some(origin))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use ardia_ui::settings::data::SettingsCall;
    use parking_lot::Mutex;
    use serde_json::json;

    use super::*;

    const SITE: &str = "https://permission.example";

    #[test]
    fn webkit_pages_hear_a_site_permission_saved_in_settings() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let _offering = crate::race_lab::offer_webkit();
        let world = crate::tab_lifecycle::tests::World::new(3);
        let there = world.hidden[..2].to_vec();
        for tab in &there {
            crate::race_lab::set_webkit_page_url(tab, Some(&format!("{SITE}/inbox")));
        }
        crate::race_lab::set_webkit_page_url(&world.hidden[2], Some("https://other.example/"));
        let state = world.app.store().snapshot();
        let profile = state.profile_order[0].clone();
        let engine_profile = state.engine_profile(&profile);
        let saved = Arc::new(Mutex::new("ask".to_owned()));
        let kept = saved.clone();
        let reads_fail = Arc::new(AtomicBool::new(false));
        let failing = reads_fail.clone();
        world
            .engine
            .set_service_handler("ac_site_settings_get", move |_, _| {
                if failing.load(Ordering::SeqCst) {
                    return Err(ardia_engine::EngineError::failed("the read failed"));
                }
                let value = kept.lock().clone();
                Ok(json!({ NOTIFICATIONS: { "value": value, "isDefault": value == "ask" } }))
            });
        let written = saved.clone();
        world
            .engine
            .set_service_handler("ac_site_settings_set", move |_, args| {
                *written.lock() = match args["value"].as_str().unwrap_or_default() {
                    "default" => "ask".to_owned(),
                    value => value.to_owned(),
                };
                Ok(json!({ "ok": true }))
            });
        world
            .engine
            .set_service_handler("ac_site_settings_reset", move |_, _| {
                *saved.lock() = "ask".to_owned();
                Ok(json!({ "ok": true }))
            });
        let hears = |step: &str, expected: Option<bool>, told: &str| {
            for _ in 0..4 {
                world.pump();
                world.app.poll_parked();
            }
            assert_eq!(
                answer(&engine_profile, SITE, NOTIFICATIONS),
                expected,
                "{step}"
            );
            let mut heard = crate::race_lab::take_webkit_permissions(SITE);
            heard.sort();
            heard.dedup();
            let mut all: Vec<_> = there
                .iter()
                .map(|tab| (tab.clone(), told.to_owned()))
                .collect();
            all.sort();
            assert_eq!(
                heard, all,
                "{step}: every open page of the site hears it, no other"
            );
        };
        for failed in [false, true] {
            reads_fail.store(failed, Ordering::SeqCst);
            for (value, expected, told) in [
                ("allow", Some(true), "granted"),
                ("block", Some(false), "denied"),
                ("default", None, "default"),
                ("allow", Some(true), "granted"),
            ] {
                let _saving = world.app.run_settings_call(SettingsCall::SetSiteSetting {
                    profile: profile.clone(),
                    origin: SITE.into(),
                    kind: NOTIFICATIONS.into(),
                    value: value.into(),
                });
                hears(&format!("{value}, read failed: {failed}"), expected, told);
            }
            let _resetting = world.app.run_settings_call(SettingsCall::ResetSite {
                profile: profile.clone(),
                origin: SITE.into(),
            });
            hears(&format!("reset, read failed: {failed}"), None, "default");
        }
        for tab in &world.hidden {
            crate::race_lab::set_webkit_page_url(tab, None);
        }
    }
}
