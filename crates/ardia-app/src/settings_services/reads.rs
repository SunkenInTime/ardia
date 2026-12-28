use std::future::Future;

use ardia_ui::host_data::HostTopics;
use ardia_ui::settings::data::SettingsQuery;
use serde_json::Value;

use super::SettingsServices;
use crate::coordinator::AppCoordinator;

impl SettingsServices {
    fn finish_read(&mut self, query: &SettingsQuery, read: u64, answer: Option<Value>) -> bool {
        if self.newest_reads.get(query) != Some(&read) {
            return false;
        }
        let Some(value) = answer else {
            self.asked.remove(query);
            return false;
        };
        self.values.insert(query.clone(), value);
        true
    }
}

impl AppCoordinator {
    pub(super) fn store_newest_answer(
        &self,
        query: SettingsQuery,
        answer: impl Future<Output = Option<Value>> + 'static,
        still_wanted: impl FnOnce(&AppCoordinator) -> bool + 'static,
    ) {
        let read = self.bridge.lock().settings_services.begin_read(&query);
        #[cfg(test)]
        let answer = self.held_or(answer);
        let me = self.weak();
        self.spawn(async move {
            let answer = answer.await;
            let Some(me) = me.upgrade().filter(|me| still_wanted(me)) else {
                return;
            };
            let stored = me
                .bridge
                .lock()
                .settings_services
                .finish_read(&query, read, answer);
            if !stored {
                return;
            }
            if query == SettingsQuery::ControlApprovals
                && let Some(approvals) = me.cached_settings_value(&query)
            {
                me.arm_approvals_recheck(&approvals);
            }
            me.signal.emit(HostTopics::SYNC);
        });
    }

    #[cfg(test)]
    fn held_or(
        &self,
        answer: impl Future<Output = Option<Value>> + 'static,
    ) -> impl Future<Output = Option<Value>> + 'static {
        let mut bridge = self.bridge.lock();
        let held = bridge.settings_services.held.as_mut().map(|held| {
            let (sender, receiver) = futures::channel::oneshot::channel();
            held.push(sender);
            receiver
        });
        async move {
            match held {
                Some(held) => held.await.unwrap_or_default(),
                None => answer.await,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use ardia_engine::MockBrowserEngine;
    use serde_json::json;

    use super::*;
    use crate::coordinator::CoordinatorConfig;

    const ORDERS: [[usize; 3]; 6] = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];

    struct Rig {
        app: Arc<AppCoordinator>,
        queries: [SettingsQuery; 3],
        _dir: tempfile::TempDir,
    }

    fn rig() -> Rig {
        let dir = tempfile::tempdir().expect("a data folder");
        let store = Arc::new(crate::test_fixtures::fresh_store(
            ardia_state::ids::IdGen::with_launch("settings-reads"),
        ));
        let app = AppCoordinator::new(
            store,
            Arc::new(MockBrowserEngine::started()),
            CoordinatorConfig {
                data_dir: Some(dir.path().to_path_buf()),
                scratch: true,
                ..CoordinatorConfig::default()
            },
        );
        app.start();
        app.pump();
        let state = app.store().snapshot();
        let profile = state.windows[&state.window_order[0]].profile_id.clone();
        let rig = Rig {
            queries: [
                SettingsQuery::SavedInstallId,
                SettingsQuery::ControlApprovals,
                SettingsQuery::HiddenElements(profile),
            ],
            app,
            _dir: dir,
        };
        rig.settle();
        rig.app.bridge.lock().settings_services.held = Some(Vec::new());
        rig
    }

    impl Rig {
        fn settle(&self) {
            for _ in 0..4 {
                self.app.pump();
                self.app.poll_parked();
            }
        }

        fn take_held(&self) -> Vec<futures::channel::oneshot::Sender<Option<Value>>> {
            let mut bridge = self.app.bridge.lock();
            std::mem::take(
                bridge
                    .settings_services
                    .held
                    .as_mut()
                    .expect("reads are held"),
            )
        }
    }

    fn only_the_newest_read_counts_in_every_order_of_answers(at: usize) {
        let _scope = crate::control_scope::ControlScope::isolated();
        let rig = rig();
        let app = &rig.app;
        let query = &rig.queries[at];
        for (order, failing, forgets) in ORDERS
            .iter()
            .flat_map(|order| (0..8).map(move |failing| (order, failing)))
            .flat_map(|(order, failing)| [false, true].map(|forgets| (order, failing, forgets)))
        {
            let case = format!("{query:?} answers {order:?}, failing {failing:03b}, {forgets}");
            app.bridge
                .lock()
                .settings_services
                .forget(std::slice::from_ref(query));
            assert_eq!(app.settings_value_of(query), None, "{case}");
            for _ in 1..3 {
                if forgets {
                    app.refresh_settings_values(vec![query.clone()]);
                } else {
                    app.recheck_settings_values(|known| known == query);
                }
            }
            rig.settle();
            let mut held: Vec<_> = rig.take_held().into_iter().map(Some).collect();
            assert_eq!(held.len(), 3, "{case}");
            let mut expected = None;
            for read in *order {
                let sender = held[read].take().expect("each read answers once");
                if failing & (1 << read) == 0 {
                    sender.send(Some(json!(read))).expect("the read waits");
                    if read == 2 {
                        expected = Some(json!(2));
                    }
                } else {
                    drop(sender);
                }
                rig.settle();
                assert_eq!(app.cached_settings_value(query), expected, "{case}");
            }
            app.settings_value_of(query);
            rig.settle();
            let again = rig.take_held();
            assert_eq!(again.len(), usize::from(expected.is_none()), "{case}");
        }
    }

    #[test]
    fn the_newest_read_of_the_anonymous_id_counts() {
        only_the_newest_read_counts_in_every_order_of_answers(0);
    }

    #[test]
    fn the_newest_read_of_the_allowed_programs_counts() {
        only_the_newest_read_counts_in_every_order_of_answers(1);
    }

    #[test]
    fn the_newest_read_of_the_hidden_elements_counts() {
        only_the_newest_read_counts_in_every_order_of_answers(2);
    }

    #[test]
    fn allowed_programs_with_an_end_time_are_checked_again_later() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let rig = rig();
        for (until, checked_again) in [(None, false), (Some(5_000.0), true)] {
            rig.app
                .refresh_settings_values(vec![SettingsQuery::ControlApprovals]);
            let [read] = <[_; 1]>::try_from(rig.take_held()).expect("one read");
            let approvals = json!({ "approvals": [{ "key": "a", "until": until }] });
            read.send(Some(approvals)).expect("the read waits");
            rig.settle();
            assert_eq!(
                rig.app.control_gate().recheck_armed.load(Ordering::Acquire),
                checked_again,
                "{until:?}"
            );
        }
    }

    #[test]
    fn hidden_elements_that_change_during_the_first_read_are_read_again() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let rig = rig();
        let query = &rig.queries[2];
        rig.app.hidden_elements_changed_for_settings();
        assert_eq!(rig.take_held().len(), 0, "Settings never asked");
        rig.app.settings_value_of(query);
        rig.app.hidden_elements_changed_for_settings();
        let [before, after] = <[_; 2]>::try_from(rig.take_held()).expect("a second read");
        after.send(Some(json!(["new"]))).expect("the read waits");
        rig.settle();
        before.send(Some(json!(["old"]))).expect("the read waits");
        rig.settle();
        assert_eq!(rig.app.cached_settings_value(query), Some(json!(["new"])));
    }

    #[test]
    fn an_answer_for_a_forgotten_value_or_profile_is_dropped() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let rig = rig();
        for query in &rig.queries {
            rig.app.settings_value_of(query);
            let [held] = <[_; 1]>::try_from(rig.take_held()).expect("one read");
            {
                let mut bridge = rig.app.bridge.lock();
                match query.profile() {
                    Some(profile) => bridge.settings_services.forget_profile(profile),
                    None => bridge.settings_services.forget(std::slice::from_ref(query)),
                }
            }
            held.send(Some(json!("old"))).expect("the read waits");
            rig.settle();
            assert_eq!(rig.app.cached_settings_value(query), None, "{query:?}");
        }
    }
}
