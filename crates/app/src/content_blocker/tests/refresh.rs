use super::*;
use crate::tab_lifecycle::tests::World;
use engine::mock_gate::HeldKind;
use futures::FutureExt;

fn fixture() -> World {
    let world = World::new(0);
    world
        .app
        .set_content_blocker_extension(Some("blocker-fixture".into()));
    world.engine.set_evaluator(|_, code| {
        let value = if code.contains("fetch('/assets/assets.json')") {
            json!({"lists": [{"id":"old","enabled":true}], "enabled":true,
                "allowedHosts":["old.example"], "userFilters":"||old.example^"})
        } else {
            json!("||old.example^")
        };
        Ok(Some(json!({"value":value})))
    });
    world
}

#[test]
fn a_refresh_overtaken_while_reading_my_filters_requests_the_new_source() {
    let world = fixture();
    let gate = world.engine.gate();
    gate.hold(|kind| matches!(kind, HeldKind::Evaluate {code, ..} if code.contains("selectedFilterLists.includes")));
    let mut read = std::pin::pin!(world.app.read_content_blocker(None).unwrap());
    assert!(read.as_mut().now_or_never().is_none());
    assert_eq!(gate.held().len(), 1);
    assert!(world.app.content_blocker_view().unwrap().stats.ready);
    world
        .app
        .bridge
        .lock()
        .blocker
        .set_default(EngineProfileId::from_raw(999));
    assert_eq!(gate.release_all(), 1);
    assert_eq!(read.now_or_never(), Some(bridge_read::ReadEnd::Moved));
}

#[test]
fn an_old_launch_read_cannot_replace_a_reopened_profiles_settings() {
    let world = fixture();
    let app = &world.app;
    let gate = world.engine.gate();
    gate.hold(|kind| matches!(kind, HeldKind::Evaluate { .. }));
    let mut read = std::pin::pin!(
        app.read_content_blocker(Some(app.clock_now() + OP_SECONDS))
            .unwrap()
    );
    assert!(read.as_mut().now_or_never().is_none());
    let profile = app.blocker_default_profile().unwrap();
    app.close_blocker_for_profile(profile);
    assert_eq!(app.blocker_default_profile(), Some(profile));
    gate.stop_holding();
    world.engine.set_evaluator(|_, _| {
        Ok(Some(
            json!({"value":{"lists":[],"enabled":false,"allowedHosts":[],"userFilters":""}}),
        ))
    });
    let new = app
        .read_content_blocker(Some(app.clock_now() + OP_SECONDS))
        .unwrap();
    assert_eq!(new.now_or_never(), Some(bridge_read::ReadEnd::Answered));
    let current = app.content_blocker_view().unwrap();
    assert!(!current.enabled);
    assert_eq!(gate.release_all(), 1);
    let end = read.now_or_never();
    assert_eq!(app.content_blocker_view(), Some(current));
    assert_eq!(end, Some(bridge_read::ReadEnd::Moved));
}

#[test]
fn quitting_discards_the_last_blocker_reply() {
    let world = fixture();
    let app = &world.app;
    let gate = world.engine.gate();
    gate.hold(|kind| matches!(kind, HeldKind::Evaluate { .. }));
    let mut read = std::pin::pin!(app.read_content_blocker(None).unwrap());
    assert!(read.as_mut().now_or_never().is_none());
    let before = app.content_blocker_view();
    app.shutting_down.store(true, Ordering::Release);
    gate.stop_holding();
    assert_eq!(gate.release_all(), 1);
    let end = read.now_or_never();
    assert_eq!(app.content_blocker_view(), before);
    assert_eq!(end, Some(bridge_read::ReadEnd::Failed));
}

#[derive(Clone, Copy, Debug)]
enum Step {
    List,
    Allow,
    Edit,
    Retire,
    Parsed,
}

#[derive(Clone, Copy, Debug)]
enum Retirement {
    Switch,
    Reopen,
    Quit,
}

#[test]
fn every_order_of_list_site_edit_retirement_and_parse_keeps_the_latest_rules() {
    use Step::*;
    let profile = EngineProfileId::from_raw(1).unwrap();
    let other = EngineProfileId::from_raw(999).unwrap();
    for retirement in [Retirement::Switch, Retirement::Reopen, Retirement::Quit] {
        for mut order in 0..120 {
            let mut steps = [List, Allow, Edit, Retire, Parsed];
            for i in (1..steps.len()).rev() {
                steps.swap(i, order % (i + 1));
                order /= i + 1;
            }
            let mut quitting = false;
            let mut book = BlockerBook::default();
            book.set_default(Some(profile));
            let mut data = json!({"enabled":true, "lists":[], "allowedHosts":[], "userFilters":"||old.example^"});
            let source = book.read_source().unwrap();
            let first = book.finish_read(source, false, Ok(data.clone()), true);
            let mut pending = Some(first.filters.unwrap());
            let mut installed = None;
            let mut expected = None;
            let mut view = book.view.clone();
            for (index, step) in steps.into_iter().enumerate() {
                match step {
                    List => data["lists"] = json!([{"id":"easylist","enabled":true}]),
                    Allow => data["allowedHosts"] = json!(["news.example"]),
                    Edit => data["userFilters"] = json!("||custom.example^"),
                    Retire => {
                        match retirement {
                            Retirement::Switch => book.set_default(Some(other)),
                            Retirement::Reopen => {
                                book.forget_profile(profile);
                                book.set_default(Some(profile));
                            }
                            Retirement::Quit => quitting = true,
                        }
                        continue;
                    }
                    Parsed => {
                        let (text, ticket) = pending.take().unwrap();
                        if ticket.current(&book, quitting) {
                            installed = Some(text);
                        }
                        if index == 0 {
                            expected = Some("||old.example^".to_owned());
                        }
                        assert_eq!(installed, expected, "{steps:?} {retirement:?}");
                        continue;
                    }
                }
                let source = book.read_source().unwrap();
                let update = book.finish_read(source, quitting, Ok(data.clone()), true);
                if quitting {
                    assert!(update.settings.is_none() && update.filters.is_none());
                } else {
                    view = parse_state(&data);
                    assert_eq!(update.settings, view.as_ref().map(webkit_settings));
                    let (text, ticket) = update.filters.unwrap();
                    assert!(ticket.current(&book, false));
                    installed = Some(text);
                    expected = Some(data["userFilters"].as_str().unwrap().to_owned());
                }
                assert_eq!(installed, expected, "{steps:?} {retirement:?}");
                assert_eq!(book.view, view, "{steps:?} {retirement:?}");
            }
        }
    }
}
