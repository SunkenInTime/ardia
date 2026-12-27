use std::collections::HashSet;

use super::invariants::{FIRST, KEYS, PRIVATE, SECOND, SLOTS, Slots, checked_step};
use super::plan::{
    EngineLease, Phase, Plan, PlanInput, PoolConfig, ProfileId, ProfileKey, Slot, Step,
};

const NOW: u64 = 10;
const IDLE_AFTER: u64 = 2;
const NOBODY: PlanInput = PlanInput::Use(ProfileKey::Regular(ProfileId(99)));

fn pool(max_live_engines: usize, idle_evict_after_ms: Option<u64>) -> (Plan, Slots) {
    let plan = Plan {
        config: PoolConfig {
            max_live_engines,
            idle_evict_after_ms,
        },
        closing: false,
        next_serial: 1,
    };
    let slots = KEYS.map(|key| Slot {
        in_use: key == PRIVATE,
        ..Slot::open(key)
    });
    (plan, slots)
}

fn relabelled(plan: &mut Plan, slots: &mut Slots) {
    for (serial, slot) in (1..).zip(slots.iter_mut()) {
        let key = slot.key;
        slot.phase = match slot.phase {
            Phase::Cold => Phase::Cold,
            Phase::Live(_) => Phase::Live(EngineLease { key, serial }),
            Phase::Stopping(_) => Phase::Stopping(EngineLease { key, serial }),
        };
        if slot.in_use || !slot.is_live() {
            slot.idle_since_ms = NOW;
        }
    }
    plan.next_serial = SLOTS as u64 + 1;
}

fn aged(mut slots: Slots) -> Slots {
    for slot in &mut slots {
        slot.idle_since_ms = (slot.idle_since_ms - 1).max(NOW - IDLE_AFTER);
    }
    slots
}

fn inputs(slots: &Slots) -> Vec<PlanInput> {
    let mut inputs = vec![PlanInput::Shutdown];
    for slot in slots {
        inputs.push(PlanInput::Use(slot.key));
        inputs.push(PlanInput::Release(slot.key));
        inputs.push(PlanInput::Demand(slot.key));
        inputs.extend(slot.lease().map(PlanInput::Stopped));
    }
    inputs
}

fn assert_shutdown_drains(mut plan: Plan, mut slots: Slots) {
    checked_step(&mut plan, &mut slots, NOW, PlanInput::Shutdown);
    for slot in slots {
        if let Some(lease) = slot.lease() {
            checked_step(&mut plan, &mut slots, NOW, PlanInput::Stopped(lease));
        }
    }
    assert!(slots.iter().all(|slot| slot.phase == Phase::Cold));
}

fn every_reachable_state(
    max_live_engines: usize,
    idle_evict_after_ms: Option<u64>,
) -> HashSet<(Slots, bool)> {
    let (mut plan, mut slots) = pool(max_live_engines, idle_evict_after_ms);
    relabelled(&mut plan, &mut slots);
    let mut seen = HashSet::from([(slots, false)]);
    let mut queue = vec![(plan, slots)];
    while let Some((plan, slots)) = queue.pop() {
        assert_shutdown_drains(plan, slots);
        let tick = std::iter::once((aged(slots), NOBODY));
        for (from, input) in inputs(&slots)
            .into_iter()
            .map(|input| (slots, input))
            .chain(tick)
        {
            let (mut plan, mut slots) = (plan, from);
            checked_step(&mut plan, &mut slots, NOW, input);
            relabelled(&mut plan, &mut slots);
            if seen.insert((slots, plan.closing)) {
                queue.push((plan, slots));
            }
        }
    }
    seen
}

fn live(slots: &Slots) -> usize {
    slots.iter().filter(|slot| slot.is_live()).count()
}

#[test]
fn every_reachable_state_keeps_the_pool_rules() {
    for cap in 0..=SLOTS {
        for idle in [None, Some(0), Some(IDLE_AFTER)] {
            let seen = every_reachable_state(cap, idle);
            assert!(seen.iter().any(|(slots, _)| live(slots) == SLOTS));
            let waits_for_its_old_engine = seen.iter().any(|(slots, _)| {
                slots
                    .iter()
                    .any(|slot| slot.wanted && matches!(slot.phase, Phase::Stopping(_)))
            });
            assert_eq!(waits_for_its_old_engine, cap < SLOTS || idle.is_some());
            let keeps_idle_engines = seen
                .iter()
                .any(|(slots, _)| slots.iter().any(|slot| slot.is_live() && !slot.in_use));
            assert_eq!(keeps_idle_engines, cap > 0 && idle != Some(0));
        }
    }
}

fn run(plan: &mut Plan, slots: &mut Slots, steps: &[(u64, PlanInput)]) {
    for &(now_ms, input) in steps {
        checked_step(plan, slots, now_ms, input);
    }
}

fn started(key: ProfileKey) -> [(u64, PlanInput); 2] {
    [(0, PlanInput::Use(key)), (0, PlanInput::Demand(key))]
}

#[test]
fn a_profile_in_use_starts_no_engine_until_a_tab_needs_one() {
    let (mut plan, mut slots) = pool(4, None);
    run(&mut plan, &mut slots, &[(0, PlanInput::Use(FIRST))]);
    assert_eq!(live(&slots), 0);
    run(&mut plan, &mut slots, &[(0, PlanInput::Demand(SECOND))]);
    assert_eq!(live(&slots), 0);
    run(&mut plan, &mut slots, &[(0, PlanInput::Demand(FIRST))]);
    assert!(slots[0].is_live());
}

#[test]
fn a_new_engine_over_the_cap_replaces_the_longest_idle_one() {
    let (mut plan, mut slots) = pool(2, None);
    run(&mut plan, &mut slots, &started(FIRST));
    run(&mut plan, &mut slots, &started(SECOND));
    run(
        &mut plan,
        &mut slots,
        &[
            (5, PlanInput::Release(SECOND)),
            (6, PlanInput::Release(FIRST)),
            (7, PlanInput::Demand(PRIVATE)),
        ],
    );
    assert!(slots[0].is_live());
    assert!(matches!(slots[1].phase, Phase::Stopping(_)));
    assert!(slots[2].is_live());
}

#[test]
fn engines_in_use_outlive_the_cap_until_one_is_released() {
    let (mut plan, mut slots) = pool(1, None);
    run(&mut plan, &mut slots, &started(FIRST));
    run(&mut plan, &mut slots, &started(SECOND));
    assert_eq!(live(&slots), 2);
    run(&mut plan, &mut slots, &[(9, PlanInput::Release(FIRST))]);
    assert!(!slots[0].is_live());
    assert!(slots[1].is_live());
}

#[test]
fn a_profile_reopened_while_its_engine_stops_waits_for_it_to_be_gone() {
    let (mut plan, mut slots) = pool(4, Some(0));
    run(&mut plan, &mut slots, &started(FIRST));
    run(&mut plan, &mut slots, &[(1, PlanInput::Release(FIRST))]);
    let old = slots[0].lease();
    run(&mut plan, &mut slots, &started(FIRST));
    assert_eq!(live(&slots), 0);
    let stopped = old.map(PlanInput::Stopped).unwrap_or(NOBODY);
    run(&mut plan, &mut slots, &[(2, stopped)]);
    assert!(slots[0].is_live());
    assert_ne!(slots[0].lease(), old);
}

fn closed_session_beside_an_idle_profile() -> (Plan, Slots) {
    let (mut plan, mut slots) = pool(1, None);
    for (serial, slot) in (1..).zip(slots.iter_mut()).skip(1) {
        let key = slot.key;
        slot.in_use = false;
        slot.phase = Phase::Live(EngineLease { key, serial });
    }
    slots[1].idle_since_ms = 9;
    slots[2].idle_since_ms = 2;
    plan.next_serial = 4;
    (plan, slots)
}

#[test]
fn a_closed_session_stops_before_an_idle_profile_does() {
    let (mut plan, mut slots) = closed_session_beside_an_idle_profile();
    let session = slots[2].lease().map(Step::Retire);
    assert_eq!(plan.next_step(&mut slots, NOW), session);
    assert_eq!(plan.next_step(&mut slots, NOW), None);
    assert!(slots[1].is_live());
}
