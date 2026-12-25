use std::sync::Weak;

use ardia_engine::{EngineProfileId, ProfileCommand, Services};
use ardia_state::ProfileId;
use ardia_ui::site::model::ContentBlockerCommand;
use serde_json::Value;

use crate::coordinator::AppCoordinator;
use crate::reconcile::{chromium_profile_folder, engine_default_in};

use super::{
    LAUNCH_READ_FOR, NAVIGATION_HOLD_FOR, SETTLE_AFTER_LAUNCH, blocker_owner, delay, hold, scripts,
    upgrade,
};

pub(super) async fn lists_settled(
    me: &Weak<AppCoordinator>,
    profile: EngineProfileId,
    generation: Option<u64>,
) -> Result<(), String> {
    let settled = {
        let coordinator = upgrade(me)?;
        let held = coordinator.bridge.lock().blocker.holds.generation(profile);
        if generation.is_none() || held != generation {
            return Ok(());
        }
        coordinator.blocker_call(profile, scripts::LISTS_SETTLED.into(), false)
    };
    settled
        .await
        .map(|_| ())
        .map_err(|error| format!("uBlock Origin's lists didn't finish reloading: {error}"))
}

pub(super) struct Write {
    me: Weak<AppCoordinator>,
    profile: EngineProfileId,
    unsure: bool,
}

impl Write {
    pub(super) fn send(&mut self) -> EngineProfileId {
        self.unsure = true;
        self.profile
    }

    pub(super) fn copied(mut self, answer: Result<Value, String>) -> Option<String> {
        let error = answer.err().filter(|error| error != "profile gone");
        self.unsure = error.is_some();
        error
    }
}

impl Drop for Write {
    fn drop(&mut self) {
        if !self.unsure
            && let Some(me) = self.me.upgrade()
        {
            let mut bridge = me.bridge.lock();
            bridge
                .blocker
                .writes
                .entry(self.profile)
                .or_default()
                .finish();
        }
    }
}

pub(super) fn finish(write: Option<Write>, certain: bool) {
    if let Some(mut write) = write {
        write.unsure = !certain;
    }
}

impl AppCoordinator {
    pub(super) fn start_writes(&self, profiles: Vec<EngineProfileId>) -> Vec<Write> {
        let mut bridge = self.bridge.lock();
        let start = |profile| {
            bridge.blocker.writes.entry(profile).or_default().start();
            Write {
                me: self.weak(),
                profile,
                unsure: false,
            }
        };
        profiles.into_iter().map(start).collect()
    }

    pub(super) fn start_switching(
        &self,
        command: &ContentBlockerCommand,
        profile: EngineProfileId,
    ) -> Option<Write> {
        matches!(command, ContentBlockerCommand::SetEnabled(_))
            .then(|| self.start_writes(vec![profile]).pop())
            .flatten()
    }

    pub(crate) fn bring_back_blocker(&self, profile: &ProfileId) {
        let owner = blocker_owner(profile);
        if let (Some(id), Some(engine)) = (self.engine_profile(&owner), self.engine())
            && self.bridge.lock().blocker.maybe_lost.contains(&id)
        {
            self.look_for_lost_blocker(&owner, id, engine.as_ref());
        }
        self.start_missed_blocker(profile);
    }

    pub(super) fn hold_blocker_navigations(&self, profile: EngineProfileId) {
        if self.blocker_extension().is_none() {
            return;
        }
        let Some(engine) = self.engine() else {
            return;
        };
        let Some(generation) = self.bridge.lock().blocker.holds.hold(profile) else {
            return;
        };
        let held = engine.profile_command(
            profile,
            ProfileCommand::HoldNavigationsUntilRulesetsOf {
                extension_id: scripts::EXTENSION_ID.into(),
            },
        );
        if let Err(problem) = held {
            self.bridge.lock().blocker.holds.release(profile);
            log::info!("[blocker] profile {profile} can't hold pages for uBlock Origin: {problem}");
            return;
        }
        let me = self.weak();
        let clock = self.clock();
        let due = clock.now() + NAVIGATION_HOLD_FOR;
        self.spawn(async move {
            if clock.sleep_until("ardia-blocker-hold", due).await.is_err() {
                return;
            }
            let Some(me) = me.upgrade() else {
                return;
            };
            if me.bridge.lock().blocker.holds.expire(profile, generation) {
                ardia_telemetry::counts::count("content_blocker_navigation_hold_timed_out");
                me.send_navigation_release(
                    profile,
                    Err("uBlock Origin wasn't ready in time".into()),
                );
            }
        });
        self.end_holds_if_stored_off();
    }

    pub(super) fn end_holds_if_stored_off(&self) {
        let holds = {
            let bridge = self.bridge.lock();
            let loaded = &bridge.blocker.loaded;
            let holds = bridge.blocker.holds.all();
            if !holds.iter().any(|(held, _)| loaded.contains_key(held)) {
                return;
            }
            holds
        };
        let Some(default) = self.stored_default_profile() else {
            return;
        };
        for (profile, generation) in holds {
            let asked = self.settled_writes([default, profile]);
            let (Some(of_default), Some(own)) =
                (self.read_stored_off(default), self.read_stored_off(profile))
            else {
                continue;
            };
            let me = self.weak();
            self.spawn(async move {
                let off = [of_default.await, own.await];
                let Some(me) = me.upgrade() else {
                    return;
                };
                let now = me.settled_writes([default, profile]);
                if hold::ends_early(asked, now, off) && me.stored_default_profile() == Some(default)
                {
                    let reason = "blocking is switched off".to_owned();
                    me.finish_blocker_hold(profile, Some(generation), Err(reason));
                }
            });
        }
    }

    fn stored_default_profile(&self) -> Option<EngineProfileId> {
        self.configured_default_profile().or_else(|| {
            let state = self.store.snapshot();
            let configured = ProfileId::new(&state.settings.default_profile_id);
            let folder = chromium_profile_folder(&state.engine_profile(&configured));
            engine_default_in(self.engine()?.as_ref(), &folder)
        })
    }

    fn settled_writes(&self, profiles: [EngineProfileId; 2]) -> [Option<u64>; 2] {
        let bridge = self.bridge.lock();
        let writes = &bridge.blocker.writes;
        profiles.map(|profile| writes.get(&profile).map_or(Some(0), hold::Writes::settled))
    }

    fn read_stored_off(
        &self,
        profile: EngineProfileId,
    ) -> Option<impl Future<Output = bool> + 'static + use<>> {
        let extension = self.bridge.lock().blocker.loaded.get(&profile).cloned()?;
        let engine = self.engine()?;
        let info = engine
            .profile_info(profile)
            .ok()
            .filter(|info| !info.destroyed)?;
        let stored = Services::new(engine.as_ref(), &info.path)
            .extensions()
            .component_storage(&extension, scripts::WHITELIST_KEY);
        Some(async move {
            stored
                .await
                .is_ok_and(|answer| scripts::stored_off(&answer))
        })
    }

    pub(super) fn release_blocker_navigations(
        &self,
        profile: EngineProfileId,
        outcome: Result<(), String>,
    ) {
        if self.bridge.lock().blocker.holds.release(profile) {
            self.send_navigation_release(profile, outcome);
        }
    }

    pub(super) fn finish_blocker_hold(
        &self,
        profile: EngineProfileId,
        generation: Option<u64>,
        outcome: Result<(), String>,
    ) {
        let Some(generation) = generation else {
            return;
        };
        if self.bridge.lock().blocker.holds.expire(profile, generation) {
            self.send_navigation_release(profile, outcome);
        }
    }

    fn send_navigation_release(&self, profile: EngineProfileId, outcome: Result<(), String>) {
        let Some(engine) = self.engine() else {
            return;
        };
        let command = match outcome {
            Ok(()) => ProfileCommand::ReleaseNavigationHoldReady,
            Err(reason) => ProfileCommand::ReleaseNavigationHold { reason },
        };
        let _ = engine.profile_command(profile, command);
    }

    pub(super) fn warm_blocker(&self, profile: EngineProfileId) {
        let me = self.weak();
        let (deadline, pages_wait, generation) = {
            let now = self.clock_now();
            let mut bridge = self.bridge.lock();
            let blocker = &mut bridge.blocker;
            let deadline = if blocker.launch.settled() {
                blocker.launch_deadline
            } else {
                Some(*blocker.launch_deadline.get_or_insert(now + LAUNCH_READ_FOR))
            };
            (
                deadline,
                blocker.holds.any(),
                blocker.holds.generation(profile),
            )
        };
        let warm = self.blocker_call_with_submission(
            profile,
            scripts::LISTS_SETTLED.into(),
            true,
            None,
            deadline,
        );
        self.spawn(async move {
            if !pages_wait {
                let _ = delay(SETTLE_AFTER_LAUNCH).await;
            }
            let warmed = warm.await;
            if let Some(me) = me.upgrade() {
                me.finish_blocker_hold(
                    profile,
                    generation,
                    warmed
                        .map(|_| ())
                        .map_err(|error| format!("uBlock Origin didn't start: {error}")),
                );
                me.blocker_default_settled();
                me.follow_after_a_stand_in(profile);
            }
        });
    }

    fn follow_after_a_stand_in(&self, warmed: EngineProfileId) {
        if self.configured_default_profile() != Some(warmed)
            || !std::mem::take(&mut self.bridge.lock().blocker.stand_in)
        {
            return;
        }
        self.refresh_content_blocker();
        let follow = self.follow_default(None);
        self.spawn(async move {
            if let Err(error) = follow.await {
                log::warn!("[blocker] the other profiles didn't take the default profile's settings: {error}");
            }
        });
    }
}
