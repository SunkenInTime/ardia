use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::coordinator::AppCoordinator;
use crate::system_state::{SystemState, WatchGuard, WatchHub, current_for_hub};

impl AppCoordinator {
    pub(super) fn follow_system(
        &self,
        hub: &'static WatchHub,
        wake: Arc<super::LifecycleWake>,
    ) -> WatchGuard {
        let (me, forced) = (self.weak(), self.config.force_low_power);
        let first_power_due = AtomicBool::new(true);
        let watch = hub.watch(Arc::new(move || {
            wake.notify();
            let system = current_for_hub(Some(hub), forced);
            if !system.power_unread
                && first_power_due.swap(false, Ordering::AcqRel)
                && let Some(coordinator) = me.upgrade()
            {
                coordinator.post_effect_under(crate::counted::token(), move |coordinator| {
                    coordinator.take_over_first_power(system)
                });
            }
        }));
        let system = current_for_hub(Some(hub), forced);
        self.bridge.lock().lifecycle.system = Some(system);
        watch
    }

    fn take_over_first_power(&self, system: SystemState) {
        let reload_waits = {
            let mut bridge = self.bridge.lock();
            let book = &mut bridge.lifecycle;
            if let Some(known) = book.system.as_mut().filter(|known| known.power_unread) {
                *known = known.with_power_of(system);
            }
            book.reload_waits_for_power.take()
        };
        self.update_battery_saver(false, false);
        if let Some(launched_at) = reload_waits {
            self.reload_once_power_is_known(launched_at);
        }
    }

    pub(super) fn reload_once_power_is_known(&self, launched_at: super::Millis) {
        if self.system_now().is_some_and(|system| system.power_unread) {
            self.bridge.lock().lifecycle.reload_waits_for_power = Some(launched_at);
        } else {
            self.reload_recent_tabs(launched_at);
        }
    }

    pub(super) fn system_now(&self) -> Option<SystemState> {
        let (hub, seen) = {
            let bridge = self.bridge.lock();
            let book = &bridge.lifecycle;
            (book.watch.system.as_ref().map(WatchGuard::hub), book.system)
        };
        hub.map(|hub| current_for_hub(Some(hub), self.config.force_low_power))
            .or(seen)
    }
}
