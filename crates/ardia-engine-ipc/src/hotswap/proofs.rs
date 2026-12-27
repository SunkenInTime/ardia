use super::model::{Event, LiveEngines, World, surface, tabs};
use super::*;

fn any_epoch() -> EngineEpoch {
    EngineEpoch(kani::any())
}

fn any_tabs() -> TabSet {
    match kani::any::<u8>() % 4 {
        0 => TabSet::EMPTY,
        1 => tabs(&[1]),
        2 => tabs(&[2]),
        _ => tabs(&[1, 2]),
    }
}

fn any_config() -> HotSwapConfig {
    HotSwapConfig {
        ready_timeout_ms: kani::any(),
        surface_timeout_ms: kani::any(),
        drain_timeout_ms: kani::any(),
    }
}

fn any_state() -> HotSwapState {
    let active = any_epoch();
    match kani::any::<u8>() % 4 {
        0 => HotSwapState::Steady { active },
        1 => HotSwapState::WarmingStandby {
            active,
            standby: any_epoch(),
            replay_tabs: any_tabs(),
            deadline_ms: kani::any(),
        },
        2 => HotSwapState::CutoverPending {
            active,
            standby: any_epoch(),
            visible: any_tabs(),
            awaiting: any_tabs(),
            deadline_ms: kani::any(),
        },
        _ => HotSwapState::DrainingOld {
            active,
            retiring: any_epoch(),
            deadline_ms: kani::any(),
        },
    }
}

fn any_consistent_world() -> World {
    let world = World {
        swap: HotSwap {
            config: any_config(),
            state: any_state(),
            last_issued: any_epoch(),
            active_lost: kani::any(),
        },
        now_ms: kani::any(),
        live: LiveEngines([any_epoch(), any_epoch()]),
        visible: any_tabs(),
        painted: kani::any(),
    };
    kani::assume(world.is_consistent());
    world
}

fn any_event() -> Event {
    let epoch = any_epoch();
    match kani::any::<u8>() % 8 {
        0 => Event::Request(any_tabs()),
        1 => Event::Adopt(epoch),
        2 => Event::Step(HotSwapInput::Visible(any_tabs())),
        3 => Event::Step(HotSwapInput::Ready { epoch }),
        4 => Event::Step(surface(
            epoch,
            kani::any_where(|tab: &u64| *tab <= 2),
            (kani::any(), kani::any()),
        )),
        5 => Event::Step(HotSwapInput::Lost { epoch }),
        6 => Event::Step(HotSwapInput::Cancel),
        _ => Event::Step(HotSwapInput::Tick),
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn any_event_keeps_two_engines_at_most_and_never_moves_the_active_epoch_back() {
    assert!(World::new(any_config(), kani::any()).is_consistent());
    let mut world = any_consistent_world();
    world.now_ms = world.now_ms.saturating_add(kani::any());
    world.apply(any_event());
}

#[kani::proof]
#[kani::unwind(5)]
fn every_swap_settles_at_its_deadline_without_a_leaked_engine() {
    any_consistent_world().settle();
}
