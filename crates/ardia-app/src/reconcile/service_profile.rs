use ardia_ui::settings::data::{CallReply, SettingsCall};
use futures::channel::oneshot;

use crate::coordinator::AppCoordinator;

impl AppCoordinator {
    pub(crate) fn with_service_profile(
        &self,
        profile: &ardia_state::ProfileId,
        then: impl FnOnce(&AppCoordinator, Option<String>) + Send + 'static,
    ) {
        if let Some(dir) = self.service_profile_dir(profile) {
            return then(self, Some(dir));
        }
        let wanted = profile.clone();
        self.when_profile_loaded(
            profile,
            Box::new(move |me: &AppCoordinator| {
                let dir = me.service_profile_dir(&wanted);
                then(me, dir)
            }),
        );
    }

    pub(crate) fn run_settings_call(&self, call: SettingsCall) -> CallReply {
        let Some(profile) = call.profile().cloned() else {
            return self.settings_call_in(call, None);
        };
        if let Some(dir) = self.service_profile_dir(&profile) {
            return self.settings_call_in(call, Some(dir));
        }
        let (answer, reply) = oneshot::channel();
        self.with_service_profile(&profile, move |me, dir| {
            let result = me.settings_call_in(call, dir);
            me.spawn(async move {
                if let Ok(result) = result.await {
                    let _ = answer.send(result);
                }
            });
        });
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_call_loads_a_profile_the_engine_unloaded_on_its_own() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let store = std::sync::Arc::new(ardia_state::BrowserStore::in_memory(
            ardia_ui::mock::fresh_state(),
            ardia_state::ids::IdGen::with_launch("service-profile-unloaded"),
        ));
        let mock = std::sync::Arc::new(ardia_engine::MockBrowserEngine::started());
        let app = AppCoordinator::new(
            store,
            mock.clone(),
            crate::coordinator::CoordinatorConfig::default(),
        );
        app.start();
        let work = app
            .dispatch_action(ardia_state::actions::Action::CreateProfile {
                name: "Work".into(),
                color: None,
                icon: None,
            })
            .unwrap()
            .profile
            .unwrap();
        let settle = || {
            for _ in 0..24 {
                if app.pump().rounds == 0 && app.poll_parked() == 0 {
                    break;
                }
            }
        };
        settle();
        for profile in [work, ardia_state::ProfileId::default_profile()] {
            let asked = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
            let ask = || {
                let asked = asked.clone();
                app.with_service_profile(&profile, move |_, dir| asked.lock().push(dir));
                settle();
            };
            ask();
            let first = app.engine_profile(&profile).expect("a call loads it");
            ardia_engine::BrowserEngine::release_profile(mock.as_ref(), first).unwrap();
            assert_eq!(app.service_profile_dir(&profile), None);
            ask();
            assert_ne!(app.engine_profile(&profile), None);
            let asked = asked.lock();
            assert_eq!(asked.len(), 2, "each call goes ahead exactly once");
            assert!(asked.iter().all(Option::is_some), "{profile}: {asked:?}");
        }
    }

    #[test]
    fn a_settings_save_opens_the_profile_the_engine_closed_and_works_the_first_time() {
        use ardia_ui::settings::data::Secret;

        let _scope = crate::control_scope::ControlScope::isolated();
        let profile = ardia_state::ProfileId::default_profile();
        let (origin, username) = ("https://example.com".to_owned(), "tester".to_owned());
        let saves = [
            (
                "ac_autofill_save_card",
                SettingsCall::SaveCard {
                    profile: profile.clone(),
                    card: serde_json::json!({}),
                    number: Some(Secret("4111111111111111".into())),
                },
            ),
            (
                "ac_autofill_save_address",
                SettingsCall::SaveAddress {
                    profile: profile.clone(),
                    address: serde_json::json!({ "name": "Tester" }),
                },
            ),
            (
                "ac_autofill_remove",
                SettingsCall::RemoveAutofill {
                    profile: profile.clone(),
                    id: "card-1".into(),
                },
            ),
            (
                "ac_passwords_update",
                SettingsCall::UpdatePassword {
                    profile: profile.clone(),
                    origin: origin.clone(),
                    username: username.clone(),
                    new_username: None,
                    password: Secret("changed".into()),
                },
            ),
            (
                "ac_passwords_remove",
                SettingsCall::RemovePassword {
                    profile: profile.clone(),
                    origin: origin.clone(),
                    username,
                },
            ),
            (
                "ac_passwords_allow",
                SettingsCall::AllowSaving {
                    profile: profile.clone(),
                    origin,
                },
            ),
        ];
        for (service, save) in saves {
            let store = std::sync::Arc::new(ardia_state::BrowserStore::in_memory(
                ardia_ui::mock::fresh_state(),
                ardia_state::ids::IdGen::with_launch("settings-profile-unloaded"),
            ));
            let mock = std::sync::Arc::new(ardia_engine::MockBrowserEngine::started());
            mock.set_service_handler(service, |_, _| Ok(serde_json::json!({ "id": "saved" })));
            let app = AppCoordinator::new(
                store,
                mock.clone(),
                crate::coordinator::CoordinatorConfig::default(),
            );
            app.start();
            let settle = || {
                for _ in 0..24 {
                    if app.pump().rounds == 0 && app.poll_parked() == 0 {
                        break;
                    }
                }
            };
            app.with_service_profile(&profile, |_, _| {});
            settle();
            let loaded = app.engine_profile(&profile).expect("the profile is open");
            ardia_engine::BrowserEngine::release_profile(mock.as_ref(), loaded).unwrap();
            let mut saved = app.run_settings_call(save);
            settle();
            let answer = saved.try_recv().unwrap();
            assert!(matches!(answer, Some(Ok(_))), "{service}: {answer:?}");
        }
    }
}
