use super::*;
use crate::import_run::cases::{chrome, coordinator};
use crate::import_run::tests::chrome_fixture_key;
use parking_lot::Mutex;

fn finish(app: &AppCoordinator, plan: ImportPlan) -> ardia_ui::host_data::ImportProgress {
    run(app, plan);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let progress = app.import_progress().unwrap();
        if progress.finished {
            return progress;
        }
        assert!(std::time::Instant::now() < deadline, "the import finishes");
        app.pump();
        app.poll_parked();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn an_approved_key_opens_one_import_and_never_one_that_skips_it() {
    let _serial = crate::telemetry::test_client::serial();
    let landed = Arc::new(Mutex::new((0, 0)));
    let (cards, passwords) = (Arc::clone(&landed), Arc::clone(&landed));
    let app = coordinator(move |engine| {
        engine.set_service_handler("ac_bookmarks_apply", |_, _| Ok(json!({ "skipped": 0 })));
        engine.set_service_handler("ac_autofill_import", move |_, args| {
            let count = |key: &str| args[key].as_array().map_or(0, Vec::len);
            cards.lock().0 += count("cards");
            Ok(json!({ "addresses": count("addresses"), "cards": count("cards") }))
        });
        engine.set_service_handler("ac_passwords_add", move |_, _| {
            passwords.lock().1 += 1;
            Ok(json!({ "ok": true }))
        });
    });
    let approve = || {
        let mut bridge = app.bridge.lock();
        let keys = &mut bridge.unlocked.keys;
        assert!(keys.is_empty(), "an earlier import left its key behind");
        keys.insert("chrome".into(), chrome_fixture_key());
    };

    approve();
    let mut skipping = chrome(&["bookmarks", "autofill"]);
    skipping.without_key = true;
    let progress = finish(&app, skipping);
    let locked = progress.notes.iter().any(|n| n.contains("3 saved cards"));
    assert!(locked, "the cards were read: {:?}", progress.notes);
    assert_eq!(*landed.lock(), (0, 0));

    approve();
    let mut nothing = chrome(&[]);
    nothing.without_key = true;
    finish(&app, nothing);

    approve();
    finish(&app, chrome(&["passwords", "autofill"]));
    let (cards, passwords) = *landed.lock();
    assert!(cards > 0 && passwords > 0, "{cards} {passwords}");
    assert!(app.bridge.lock().unlocked.keys.is_empty());
}
