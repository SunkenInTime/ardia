use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use ardia_state::actions::Action;
use ardia_state::{Millis, ProfileId};
use futures::channel::oneshot;

use super::{HistoryLoad, HistoryLoadState};
use crate::coordinator::AppCoordinator;

const LATE_REPORT: Duration = Duration::from_secs(1);

pub(super) type ClearedRange = (Millis, Millis);

struct RangeClear {
    engine: String,
    still_listed: Option<ClearedRange>,
    ticket: Arc<()>,
    reported: bool,
    reports_until: Option<Instant>,
    waiting: Vec<oneshot::Sender<()>>,
}

enum Wait {
    Answer(oneshot::Receiver<()>),
    Until(Instant),
}

#[derive(Default)]
pub(crate) struct RangeClears(Vec<RangeClear>);

impl RangeClears {
    pub(super) fn claim_all(
        &mut self,
        engine: &str,
        reports: usize,
        now: Instant,
    ) -> Option<Vec<ClearedRange>> {
        self.forget_settled(now);
        let mut unclaimed = reports;
        let mut ranges = Vec::new();
        for clear in &mut self.0 {
            if unclaimed > 0 && clear.engine == engine && !clear.reported {
                unclaimed -= 1;
                clear.reported = true;
                ranges.extend(clear.still_listed);
            }
        }
        (unclaimed == 0).then_some(ranges)
    }

    fn forget_settled(&mut self, now: Instant) {
        self.0
            .retain(|clear| clear.reports_until.is_none_or(|until| now < until));
    }

    fn wait(&mut self, engine: &str, now: Instant) -> Option<Wait> {
        self.forget_settled(now);
        let mut running = self.0.iter_mut().filter(|clear| clear.engine == engine);
        if let Some(clear) = running.find(|clear| clear.reports_until.is_none()) {
            let (answered, answer) = oneshot::channel();
            clear.waiting.push(answered);
            return Some(Wait::Answer(answer));
        }
        let ends = self.0.iter().filter(|clear| clear.engine == engine);
        ends.filter_map(|clear| clear.reports_until)
            .max()
            .map(Wait::Until)
    }

    fn unlist(&mut self, engine: &str, range: ClearedRange) {
        let listed =
            |clear: &&mut RangeClear| clear.engine == engine && clear.still_listed == Some(range);
        if let Some(clear) = self.0.iter_mut().find(listed) {
            clear.still_listed = None;
        }
    }
}

pub(crate) struct RunningRangeClear {
    app: Weak<AppCoordinator>,
    ticket: Arc<()>,
    refused: bool,
}

impl RunningRangeClear {
    pub(crate) fn begin(app: &AppCoordinator, engine: &str, range: ClearedRange) -> Self {
        let ticket = Arc::new(());
        app.bridge.lock().range_clears.0.push(RangeClear {
            engine: engine.to_owned(),
            still_listed: Some(range),
            ticket: ticket.clone(),
            reported: false,
            reports_until: None,
            waiting: Vec::new(),
        });
        Self {
            app: app.weak(),
            ticket,
            refused: false,
        }
    }

    pub(crate) fn answered(mut self, refused: bool) {
        self.refused = refused;
    }
}

impl Drop for RunningRangeClear {
    fn drop(&mut self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let settles = app.clock_now() + LATE_REPORT;
        let wiped = {
            let mut bridge = app.bridge.lock();
            let clears = &mut bridge.range_clears.0;
            let mine = |clear: &RangeClear| Arc::ptr_eq(&clear.ticket, &self.ticket);
            let Some(at) = clears.iter().position(mine) else {
                return;
            };
            if self.refused {
                let clear = clears.remove(at);
                clear.reported.then_some(clear.engine)
            } else {
                clears[at].reports_until = Some(settles);
                clears[at].waiting.clear();
                None
            }
        };
        if let Some(engine) = wiped {
            app.drop_history_copies(&engine);
            app.store
                .commit_histories(|histories| histories.wiped(engine));
        }
    }
}

impl HistoryLoad {
    pub(super) async fn range_clears_settle(&self, app: &Weak<AppCoordinator>) {
        loop {
            let (wait, clock) = {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let now = app.clock_now();
                let mut bridge = app.bridge.lock();
                let copies = matches!(
                    bridge.history_loaded.get(&self.profile),
                    Some(HistoryLoadState::Carrying { .. })
                );
                let wait = copies.then(|| bridge.range_clears.wait(&self.engine, now));
                (wait.flatten(), app.clock())
            };
            match wait {
                None => return,
                Some(Wait::Answer(answer)) => {
                    let _ = answer.await;
                }
                Some(Wait::Until(settled)) => {
                    let _ = clock.sleep_until("ardia-history-copy", settled).await;
                }
            }
        }
    }
}

impl HistoryLoadState {
    fn forgets_between(&mut self, range: ClearedRange) -> bool {
        let Self::Carrying { deleted, .. } = self else {
            return false;
        };
        deleted.ranges.push(range);
        true
    }
}

impl AppCoordinator {
    fn drop_history_copies(&self, engine: &str) {
        let state = self.store.snapshot();
        self.bridge.lock().history_loaded.retain(|owner, load| {
            let copies = matches!(load, HistoryLoadState::Carrying { .. });
            !copies || state.engine_profile(owner) != engine
        });
        self.wake();
    }

    pub(crate) fn forget_visits_between(
        &self,
        profile: &ProfileId,
        since: Option<Millis>,
        until: Millis,
    ) {
        let state = self.store.snapshot();
        let engine = state.engine_profile(profile);
        {
            let mut bridge = self.bridge.lock();
            let range = since.map(|since| (since, until));
            if let Some(range) = range {
                bridge.range_clears.unlist(&engine, range);
            }
            bridge.history_loaded.retain(|owner, load| {
                state.engine_profile(owner) != engine
                    || range.is_some_and(|range| load.forgets_between(range))
            });
        }
        self.dispatch_quietly(Action::ClearHistory {
            profile: profile.clone(),
            since,
            until,
        });
        self.wake();
    }
}
