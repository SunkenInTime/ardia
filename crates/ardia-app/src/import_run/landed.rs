use ardia_ui::settings::data::SettingsQuery;

use super::*;

impl AppCoordinator {
    pub(super) fn show_imported(&self, profile: &ProfileId, kind: &str) {
        match kind {
            "history" => self.reload_engine_history(profile),
            "passwords" => self.refetch_saved_data(profile, |query| {
                matches!(query, SettingsQuery::Passwords(_))
            }),
            "autofill" | "cards" => self.refetch_saved_data(profile, |query| {
                matches!(query, SettingsQuery::Addresses(_) | SettingsQuery::Cards(_))
            }),
            "bookmarks" | "cookies" => {}
            other => log::warn!("imported {other} may not show until the next start"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::cases::{apply, begin, chrome, coordinator_and_engine, history_rows, settle};
    use super::super::services::HISTORY_BATCH;
    use super::*;
    use ardia_engine::MockBrowserEngine;
    use ardia_engine::mock::MockCall;
    use parking_lot::Mutex;

    type Saved = Arc<Mutex<Vec<Value>>>;

    fn keeps_history(engine: &MockBrowserEngine) {
        let saved = Saved::default();
        let (written, read) = (saved.clone(), saved);
        engine.set_service_handler("ac_history_import", move |_, args| {
            written
                .lock()
                .extend(args["rows"].as_array().unwrap().iter().map(
                    |row| json!({ "u": row["u"], "t": row["t"], "n": row["n"], "v": [row["l"]] }),
                ));
            Ok(json!({ "ok": true }))
        });
        engine.set_service_handler("ac_history_query", move |_, _| {
            Ok(json!({ "entries": *read.lock() }))
        });
    }

    fn listed(app: &AppCoordinator) -> usize {
        let state = app.store().snapshot();
        state
            .history_of(&state.last_active_profile())
            .map_or(0, |history| history.entries().count())
    }

    #[test]
    fn imported_history_shows_without_a_restart_and_after_a_second_import() {
        let (app, _) = coordinator_and_engine(keeps_history);
        settle(&app);
        assert_eq!(listed(&app), 0);
        for rows in [2, 3] {
            apply(&app, chrome(&["history"]), vec![history_rows(rows)]);
            settle(&app);
            assert_eq!(listed(&app), rows);
        }
    }

    #[test]
    fn a_cancelled_import_shows_the_history_that_had_landed() {
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (app, engine) = coordinator_and_engine(keeps_history);
        settle(&app);
        engine.set_service_handler("ac_history_query", |_, _| {
            Ok(json!({ "entries": [{ "u": "https://h0.example/", "t": "", "v": [1] }] }))
        });
        engine.set_service_handler("ac_history_import", move |_, _| {
            stop.store(true, Ordering::Release);
            Ok(json!({ "ok": true }))
        });
        let plan = chrome(&["history"]);
        let run = begin(&app, &plan);
        let read = vec![history_rows(HISTORY_BATCH + 1)];
        app.apply_import(run, &cancel, plan, Ok(read), None);
        settle(&app);
        assert_eq!(listed(&app), 1);
    }

    #[test]
    fn open_settings_lists_show_imported_passwords_addresses_and_cards() {
        let lists = [
            "ac_passwords_list",
            "ac_autofill_addresses",
            "ac_autofill_cards",
        ];
        let (app, engine) = coordinator_and_engine(|engine| {
            for list in lists {
                engine.set_service_handler(list, |_, _| Ok(json!({ "rows": "old" })));
            }
            engine.set_service_handler("ac_passwords_add", |_, _| Ok(json!({ "ok": true })));
            engine.set_service_handler("ac_autofill_import", |_, _| {
                Ok(json!({ "addresses": 1, "cards": 0 }))
            });
        });
        let profile = app.store().snapshot().last_active_profile();
        let queries = [
            SettingsQuery::Passwords(profile.clone()),
            SettingsQuery::Addresses(profile.clone()),
            SettingsQuery::Cards(profile),
        ];
        let read = || ReadProfile {
            passwords: Some(Ok(vec![Credential {
                url: "https://saved.example/".into(),
                username: "alex".into(),
                password: zeroize::Zeroizing::new("pw".into()),
                realm: None,
            }])),
            autofill: Some(Ok((
                vec![crate::import_readers::ImportedAddress {
                    name: Some("Alex".into()),
                    ..Default::default()
                }],
                Vec::new(),
            ))),
            ..ReadProfile::default()
        };
        let asked = |engine: &MockBrowserEngine| {
            let calls = engine.take_calls();
            lists.map(|list| {
                calls
                    .iter()
                    .filter(|call| matches!(call, MockCall::Service { name, .. } if name == list))
                    .count()
            })
        };
        settle(&app);
        asked(&engine);
        apply(&app, chrome(&["passwords", "autofill"]), vec![read()]);
        settle(&app);
        assert_eq!(asked(&engine), [0, 0, 0], "lists nobody opened stay unread");

        for query in &queries {
            assert_eq!(app.settings_value_of(query), None);
        }
        settle(&app);
        for (query, list) in queries.iter().zip(lists) {
            assert_eq!(app.settings_value_of(query).unwrap()["rows"], "old");
            engine.set_service_handler(list, |_, _| Ok(json!({ "rows": "new" })));
        }
        apply(&app, chrome(&["passwords", "autofill"]), vec![read()]);
        settle(&app);
        for query in &queries {
            assert_eq!(app.settings_value_of(query).unwrap()["rows"], "new");
        }
    }
}
