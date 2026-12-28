use std::sync::LazyLock;
use std::time::Instant;

use ardia_state::TabId;
use ardia_state::model::Millis;
use ardia_state::tabs::Tab;

use super::{LifecycleBook, RECENTLY_AUDIBLE_MS, SleepVeto, UNUSED_SWEEP_MS};

static LAUNCHED: LazyLock<(Millis, Instant)> =
    LazyLock::new(|| (ardia_state::store::now_ms(), Instant::now()));

pub(crate) fn lifecycle_now() -> Millis {
    let launched = *LAUNCHED;
    steady_time(launched, Instant::now())
}

pub(super) fn steady_time((wall, started): (Millis, Instant), at: Instant) -> Millis {
    wall.saturating_add(at.saturating_duration_since(started).as_millis() as Millis)
}

#[derive(Debug)]
pub(super) struct UnusedRefusal {
    ask_again_at: Millis,
    refusals: Millis,
    seen_window: Option<Millis>,
}

fn unused_retry_ms(veto: Option<SleepVeto>, refusals: Millis) -> Millis {
    match veto {
        Some(SleepVeto::RecentlyAudible) if refusals == 0 => RECENTLY_AUDIBLE_MS,
        Some(SleepVeto::RecentlySeen) => UNUSED_SWEEP_MS,
        _ => UNUSED_SWEEP_MS * (refusals + 1).min(3),
    }
}

impl LifecycleBook {
    pub(crate) fn note_page_opened(&mut self, tab: &TabId) {
        self.seen_at.insert(tab.clone(), lifecycle_now());
    }

    pub(super) fn last_seen(&self, tab: &Tab, now: Millis) -> Millis {
        let seen = self.seen_at.get(&tab.id).copied();
        seen.unwrap_or(tab.last_active_at).min(now)
    }

    pub(super) fn unused_ask_again(&self, tab: &TabId) -> Millis {
        self.unused_refused
            .get(tab)
            .map_or(0, |refused| refused.ask_again_at)
    }

    pub(super) fn note_unused_refusal(
        &mut self,
        tab: TabId,
        veto: Option<SleepVeto>,
        window_ms: Millis,
        now: Millis,
    ) {
        let seen_window = (veto == Some(SleepVeto::RecentlySeen)).then_some(window_ms);
        let last = self.unused_refused.remove(&tab);
        let same = last.filter(|last| last.seen_window == seen_window);
        let confirmed = seen_window.is_some()
            && same.as_ref().is_some_and(|last| {
                let full_wait_ms = if last.refusals > 1 { window_ms } else { 0 };
                now - last.ask_again_at - full_wait_ms < UNUSED_SWEEP_MS
            });
        let same = same.filter(|_| confirmed || seen_window.is_none());
        let refusals = same.map_or(0, |last| last.refusals);
        let retry_ms = if confirmed {
            self.seen_at.insert(tab.clone(), now);
            0
        } else {
            unused_retry_ms(veto, refusals)
        };
        let refused = UnusedRefusal {
            ask_again_at: now.saturating_add(retry_ms),
            refusals: refusals.saturating_add(1),
            seen_window,
        };
        self.unused_refused.insert(tab, refused);
    }
}
