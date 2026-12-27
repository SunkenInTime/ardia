use super::plan::{
    EngineLease, Phase, Plan, PlanInput, ProfileId, ProfileKey, SessionId, Slot, Step,
};

pub(super) const SLOTS: usize = 3;
pub(super) type Slots = [Slot; SLOTS];

pub(super) const FIRST: ProfileKey = ProfileKey::Regular(ProfileId(1));
pub(super) const SECOND: ProfileKey = ProfileKey::Regular(ProfileId(2));
pub(super) const PRIVATE: ProfileKey = ProfileKey::Private(SessionId(1));
pub(super) const KEYS: [ProfileKey; SLOTS] = [FIRST, SECOND, PRIVATE];

fn serial(slot: &Slot) -> Option<u64> {
    slot.lease().map(|lease| lease.serial)
}

pub(super) fn well_formed(plan: &Plan, slots: &Slots) -> bool {
    let mut sound = true;
    for (index, slot) in slots.iter().enumerate() {
        sound &= !slot.wanted || slot.in_use && !slot.is_live() && !plan.closing;
        if let Some(lease) = slot.lease() {
            sound &= lease.key == slot.key && lease.serial < plan.next_serial;
        }
        for other in slots.iter().skip(index + 1) {
            sound &= other.key != slot.key;
            sound &= serial(slot).is_none() || serial(slot) != serial(other);
        }
    }
    sound
}

fn names(input: PlanInput, slot: &Slot) -> bool {
    match input {
        PlanInput::Use(key) | PlanInput::Release(key) | PlanInput::Demand(key) => slot.key == key,
        PlanInput::Failed(lease) | PlanInput::Stopped(lease) => slot.lease() == Some(lease),
        PlanInput::Shutdown => true,
    }
}

pub(super) fn checked_step(plan: &mut Plan, slots: &mut Slots, now_ms: u64, input: PlanInput) {
    let before = *slots;
    plan.apply(slots, now_ms, input);
    for (old, new) in before.iter().zip(slots.iter()) {
        assert!(names(input, old) || old == new);
    }
    assert!(well_formed(plan, slots));
    for _ in 0..SLOTS {
        let before = *slots;
        match plan.next_step(slots, now_ms) {
            Some(Step::Start(lease)) => check_start(plan, &before, slots, lease),
            Some(Step::Retire(lease)) => check_retire(plan, &before, slots, lease, now_ms),
            None => break,
        }
        assert!(well_formed(plan, slots));
    }
    assert!(plan.next_step(slots, now_ms).is_none());
    check_settled(plan, slots, now_ms);
}

fn check_start(plan: &Plan, before: &Slots, after: &Slots, lease: EngineLease) {
    for (old, new) in before.iter().zip(after.iter()) {
        if old.key == lease.key {
            assert!(old.in_use && old.wanted && !plan.closing);
            assert!(old.phase == Phase::Cold && new.phase == Phase::Live(lease));
        } else {
            assert!(old == new);
        }
    }
}

fn check_retire(plan: &Plan, before: &Slots, after: &Slots, lease: EngineLease, now_ms: u64) {
    for (old, new) in before.iter().zip(after.iter()) {
        if old.key == lease.key {
            assert!(!old.in_use || plan.closing);
            assert!(old.phase == Phase::Live(lease) && new.phase == Phase::Stopping(lease));
            let longest_idle = before.iter().all(|other| {
                !other.is_live() || other.in_use || other.idle_since_ms >= old.idle_since_ms
            });
            assert!(longest_idle || plan.is_due(old, now_ms));
        } else {
            assert!(old == new);
        }
    }
}

fn check_settled(plan: &Plan, slots: &Slots, now_ms: u64) {
    let mut live = 0;
    let mut live_out_of_use = 0;
    for slot in slots {
        assert!(!slot.starts_next());
        if slot.is_live() {
            live += 1;
            live_out_of_use += usize::from(!slot.in_use);
            assert!(!plan.closing);
            assert!(slot.in_use || matches!(slot.key, ProfileKey::Regular(_)));
            assert!(slot.in_use || !plan.is_due(slot, now_ms));
        }
    }
    assert!(live <= plan.config.max_live_engines || live_out_of_use == 0);
}
