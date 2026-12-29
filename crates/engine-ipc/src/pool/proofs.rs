use super::invariants::{KEYS, PRIVATE, SLOTS, Slots, checked_step, well_formed};
use super::plan::{EngineLease, Phase, Plan, PlanInput, PoolConfig, ProfileKey, Slot};

const SERIALS: u64 = 8;

fn any_slot(key: ProfileKey) -> Slot {
    let lease = EngineLease {
        key,
        serial: kani::any_where(|serial: &u64| *serial < SERIALS),
    };
    Slot {
        key,
        in_use: kani::any(),
        wanted: kani::any(),
        idle_since_ms: kani::any(),
        phase: match kani::any::<u8>() % 3 {
            0 => Phase::Cold,
            1 => Phase::Live(lease),
            _ => Phase::Stopping(lease),
        },
    }
}

fn any_pool() -> (Plan, Slots) {
    let plan = Plan {
        config: PoolConfig {
            max_live_engines: kani::any_where(|cap: &usize| *cap <= SLOTS),
            idle_evict_after_ms: kani::any(),
        },
        closing: kani::any(),
        next_serial: kani::any_where(|serial: &u64| *serial <= SERIALS),
    };
    let slots = KEYS.map(any_slot);
    kani::assume(well_formed(&plan, &slots));
    (plan, slots)
}

fn any_key() -> ProfileKey {
    KEYS[kani::any_where(|index: &usize| *index < SLOTS)]
}

fn any_input() -> PlanInput {
    let key = any_key();
    let lease = EngineLease {
        key,
        serial: kani::any_where(|serial: &u64| *serial < SERIALS),
    };
    match kani::any::<u8>() % 6 {
        0 => PlanInput::Use(key),
        1 => PlanInput::Release(key),
        2 => PlanInput::Demand(key),
        3 => PlanInput::Failed(lease),
        4 => PlanInput::Stopped(lease),
        _ => PlanInput::Shutdown,
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn any_input_keeps_engines_in_use_alive_and_the_rest_within_the_cap() {
    let (mut plan, mut slots) = any_pool();
    checked_step(&mut plan, &mut slots, kani::any(), any_input());
}

#[kani::proof]
#[kani::unwind(5)]
fn closing_a_private_session_always_stops_its_engine() {
    let (mut plan, mut slots) = any_pool();
    let now_ms = kani::any();
    let input = PlanInput::Release(PRIVATE);
    checked_step(&mut plan, &mut slots, now_ms, input);
    let session = slots[SLOTS - 1];
    assert!(!session.in_use && !session.is_live());
    if let Some(lease) = session.lease() {
        assert!(lease.key == PRIVATE);
        plan.apply(&mut slots, now_ms, PlanInput::Stopped(lease));
    }
    assert!(slots[SLOTS - 1].phase == Phase::Cold);
}

#[kani::proof]
#[kani::unwind(5)]
fn a_closed_private_session_never_starts_an_engine_again() {
    let (mut plan, mut slots) = any_pool();
    let before = slots[SLOTS - 1];
    kani::assume(!before.in_use && !before.is_live());
    checked_step(&mut plan, &mut slots, kani::any(), any_input());
    let after = slots[SLOTS - 1];
    assert!(!after.in_use);
    assert!(after.phase == before.phase || after.phase == Phase::Cold);
}

#[kani::proof]
#[kani::unwind(5)]
fn shutdown_stops_every_engine() {
    let (mut plan, mut slots) = any_pool();
    let now_ms = kani::any();
    checked_step(&mut plan, &mut slots, now_ms, PlanInput::Shutdown);
    for slot in slots {
        assert!(!slot.is_live());
        if let Some(lease) = slot.lease() {
            plan.apply(&mut slots, now_ms, PlanInput::Stopped(lease));
        }
    }
    for slot in slots {
        assert!(slot.phase == Phase::Cold);
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn a_closing_pool_never_starts_an_engine_again() {
    let (mut plan, mut slots) = any_pool();
    let before = slots;
    kani::assume(plan.closing);
    checked_step(&mut plan, &mut slots, kani::any(), any_input());
    assert!(plan.closing);
    for (old, new) in before.iter().zip(slots.iter()) {
        assert!(!new.is_live());
        assert!(old.phase != Phase::Cold || new.phase == Phase::Cold);
    }
}
