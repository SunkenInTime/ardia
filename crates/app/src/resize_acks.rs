use std::collections::HashMap;
use std::time::Duration;

use engine::EngineTabId;

const LONGEST_ACK: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
pub struct ResizeAcks(HashMap<EngineTabId, Duration>);

impl ResizeAcks {
    pub fn note(&mut self, tab: EngineTabId, latency_ms: f64) {
        if !latency_ms.is_finite() || latency_ms < 0.0 {
            return;
        }
        let latency = Duration::from_secs_f64((latency_ms / 1000.0).min(LONGEST_ACK.as_secs_f64()));
        self.0.insert(tab, latency);
    }

    pub fn latest(&self, tab: EngineTabId) -> Option<Duration> {
        self.0.get(&tab).copied()
    }

    pub fn forget(&mut self, tab: EngineTabId) {
        self.0.remove(&tab);
    }

    pub fn keep_only(&mut self, bound: impl Fn(EngineTabId) -> bool) {
        self.0.retain(|tab, _| bound(*tab));
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

impl crate::AppCoordinator {
    pub(crate) fn note_resize_ack(&self, tab: EngineTabId, latency_ms: f64) {
        let mut bridge = self.bridge.lock();
        if bridge.tabs.by_right(&tab).is_some() {
            bridge.resize_acks.note(tab, latency_ms);
        }
    }

    pub(crate) fn note_resize_ack_event(&self, event: &engine::EngineEvent) {
        use engine::EngineEvent;
        match event {
            EngineEvent::DocumentCommitted { tab }
            | EngineEvent::RendererGone { tab, .. }
            | EngineEvent::TabWillClose { tab } => {
                self.bridge.lock().resize_acks.forget(*tab);
            }
            _ => {}
        }
    }

    pub(crate) fn invalidate_resize_acks_after_overflow(&self, resync: bool) {
        let mut bridge = self.bridge.lock();
        if resync {
            bridge.resize_acks.clear();
            return;
        }
        let bridge = &mut *bridge;
        let tabs = &bridge.tabs;
        bridge
            .resize_acks
            .keep_only(|tab| tabs.by_right(&tab).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(raw: u64) -> EngineTabId {
        EngineTabId::from_raw(raw).expect("tab id")
    }

    #[test]
    fn keeps_each_tabs_last_ack_and_forgets_closed_tabs() {
        let mut acks = ResizeAcks::default();
        assert_eq!(acks.latest(tab(1)), None);
        acks.note(tab(1), 930.0);
        acks.note(tab(2), 12.5);
        acks.note(tab(1), 450.0);
        assert_eq!(acks.latest(tab(1)), Some(Duration::from_millis(450)));
        assert_eq!(acks.latest(tab(2)), Some(Duration::from_micros(12_500)));
        acks.forget(tab(1));
        assert_eq!(acks.latest(tab(1)), None);
        assert_eq!(acks.latest(tab(2)), Some(Duration::from_micros(12_500)));
    }

    #[test]
    fn ignores_impossible_latencies_and_caps_huge_ones() {
        let mut acks = ResizeAcks::default();
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0] {
            acks.note(tab(3), bad);
            assert_eq!(acks.latest(tab(3)), None, "{bad}");
        }
        acks.note(tab(3), 1.0e12);
        assert_eq!(acks.latest(tab(3)), Some(LONGEST_ACK));
    }

    mod app {
        use std::time::Duration;

        use engine::{EngineEvent, EngineTabId};
        use state::Action;
        use ui::UiHost;

        use crate::tab_lifecycle::tests::World;

        const SLOW: Duration = Duration::from_millis(450);

        fn acked(world: &World, tab: EngineTabId) {
            world.engine.emit(EngineEvent::ResizeAcked {
                tab,
                latency_ms: 450.0,
            });
            world.pump();
        }

        fn stored(world: &World, tab: EngineTabId) -> Option<Duration> {
            world.app.bridge.lock().resize_acks.latest(tab)
        }

        #[test]
        fn a_slow_sample_ends_with_the_document_or_renderer_that_made_it() {
            let world = World::new(2);
            let tab = world.hidden[0].clone();
            let engine = world.engine_tab(&tab);
            acked(&world, engine);
            assert_eq!(world.app.resize_ack_latency(&tab), Some(SLOW));
            world
                .engine
                .emit(EngineEvent::DocumentCommitted { tab: engine });
            world.pump();
            assert_eq!(world.app.resize_ack_latency(&tab), None);

            acked(&world, engine);
            assert_eq!(world.app.resize_ack_latency(&tab), Some(SLOW));
            world.engine.emit(EngineEvent::RendererGone {
                tab: engine,
                status: "crashed".into(),
                code: 11,
            });
            world.pump();
            assert_eq!(world.app.resize_ack_latency(&tab), None);

            let other = world.hidden[1].clone();
            let other_engine = world.engine_tab(&other);
            acked(&world, other_engine);
            assert_eq!(world.app.resize_ack_latency(&other), Some(SLOW));
        }

        #[test]
        fn closing_or_unbinding_a_tab_forgets_its_sample() {
            let world = World::new(2);
            let closed = world.hidden[0].clone();
            let closed_engine = world.engine_tab(&closed);
            let unbound = world.hidden[1].clone();
            let unbound_engine = world.engine_tab(&unbound);
            acked(&world, closed_engine);
            acked(&world, unbound_engine);
            assert_eq!(stored(&world, closed_engine), Some(SLOW));
            assert_eq!(stored(&world, unbound_engine), Some(SLOW));

            world
                .app
                .dispatch_action(Action::CloseTabs {
                    tabs: vec![closed.clone()],
                    last_closes_window: false,
                })
                .expect("close");
            world.pump();
            assert_eq!(world.app.engine_tab(&closed), None);
            assert_eq!(stored(&world, closed_engine), None);

            world.app.unbind_tab(&unbound);
            assert_eq!(stored(&world, unbound_engine), None);
            assert_eq!(world.app.resize_ack_latency(&unbound), None);
        }

        #[test]
        fn unbound_tabs_never_keep_a_sample_and_overflow_prunes_strays() {
            let world = World::new(1);
            let bound = world.hidden[0].clone();
            let bound_engine = world.engine_tab(&bound);
            let stray = EngineTabId::from_raw(987_654).expect("tab id");
            acked(&world, stray);
            assert_eq!(stored(&world, stray), None);

            acked(&world, bound_engine);
            world.app.bridge.lock().resize_acks.note(stray, 900.0);
            world.engine.emit(EngineEvent::EventsDropped {
                count: 3,
                resync: false,
            });
            world.pump();
            assert_eq!(stored(&world, stray), None);
            assert_eq!(world.app.resize_ack_latency(&bound), Some(SLOW));
        }

        #[test]
        fn a_hard_overflow_forgets_every_sample_it_may_have_outlived() {
            let world = World::new(2);
            let tabs: Vec<_> = world.hidden.clone();
            for tab in &tabs {
                acked(&world, world.engine_tab(tab));
                assert_eq!(world.app.resize_ack_latency(tab), Some(SLOW));
            }
            world.engine.emit(EngineEvent::EventsDropped {
                count: 40,
                resync: true,
            });
            world.pump();
            for tab in &tabs {
                assert!(world.app.engine_tab(tab).is_some(), "{tab} stays bound");
                assert_eq!(world.app.resize_ack_latency(tab), None, "{tab}");
            }
            acked(&world, world.engine_tab(&tabs[0]));
            assert_eq!(world.app.resize_ack_latency(&tabs[0]), Some(SLOW));
        }
    }
}
