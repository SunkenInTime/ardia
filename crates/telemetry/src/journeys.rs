use std::collections::HashMap;
use std::time::Duration;

use crate::consent::Consent;
use crate::perf;

pub const MARK_KEEP_MS: i64 = 120_000;
pub const SWITCH_WINDOW_MS: i64 = 2_000;
pub const SWITCH_SETTLE_MS: i64 = 2_500;
pub const SWITCH_LOAD_GIVE_UP_MS: i64 = 20_000;
pub const NAVIGATE_REQUEST_WAIT_MS: i64 = 3_000;
pub const NAVIGATE_PAINT_WAIT_MS: i64 = 30_000;
pub const NEW_TAB_BAR_WAIT_MS: i64 = 5_000;
pub const NEW_TAB_GIVE_UP_MS: i64 = 60_000;

pub const REQUEST: &str = "request";
pub const START: &str = "start";
pub const COMMIT: &str = "commit";
pub const FCP: &str = "fcp";
pub const FRAME: &str = "frame";
pub const VIEW: &str = "view";
pub const SHOWN: &str = "shown";
pub const BAR: &str = "bar";
pub const TYPEABLE: &str = "typeable";
pub const SUGGEST: &str = "suggest";
pub const KEY: &str = "key";

#[derive(Clone, Debug, PartialEq)]
enum Pending {
    NewTab {
        key: String,
        t0: i64,
        heard: i64,
        bar_settled: bool,
    },
    Switch {
        key: String,
        t0: i64,
        heard: i64,
    },
    Navigate {
        key: String,
        t0: i64,
        until: Option<i64>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TickMode {
    #[default]
    Off,
    MarksOnly,
    Pending,
}

#[derive(Default)]
pub(crate) struct Book {
    marks: HashMap<String, Vec<(&'static str, i64)>>,
    pending: Vec<(Pending, Option<Consent>)>,
    awaiting_frame: Vec<String>,
    tick_mode: TickMode,
    tick_gen: u64,
}

fn with<R>(change: impl FnOnce(&mut Book) -> R) -> R {
    crate::scope::here(|scope| change(scope.journeys.lock().get_or_insert_with(Book::default)))
}

fn on() -> Option<Consent> {
    crate::counts::consent_in_scope().filter(|c| crate::consent::still_valid(Some(c)))
}

fn next_delay(book: &Book, now: i64) -> Option<(TickMode, Duration)> {
    if !book.pending.is_empty() {
        return Some((TickMode::Pending, crate::JOURNEY_TICK));
    }
    let oldest = book.marks.values().flatten().map(|(_, at)| *at).min()?;
    let wait_ms = (oldest + MARK_KEEP_MS - now).max(1_000) as u64;
    Some((TickMode::MarksOnly, Duration::from_millis(wait_ms)))
}

pub(crate) fn arm_if_needed() {
    let Some(client) = crate::client() else {
        return;
    };
    let now = crate::ids::now_ms();
    let schedule = with(|book| {
        let (wanted, delay) = next_delay(book, now)?;
        let upgrade = matches!(
            (book.tick_mode, wanted),
            (TickMode::Off, _) | (TickMode::MarksOnly, TickMode::Pending)
        );
        if !upgrade {
            return None;
        }
        book.tick_mode = wanted;
        book.tick_gen = book.tick_gen.wrapping_add(1);
        Some((book.tick_gen, delay))
    });
    if let Some((generation, delay)) = schedule {
        client.rescheduling(delay, move || tick(generation, crate::ids::now_ms()));
    }
}

fn tick(generation: u64, now: i64) -> Option<Duration> {
    let (settled, next) = with(|book| {
        if book.tick_gen != generation {
            return (Vec::new(), None);
        }
        let settled = settle_locked(book, now);
        match next_delay(book, now) {
            Some((mode, delay)) => {
                book.tick_mode = mode;
                (settled, Some(delay))
            }
            None => {
                book.tick_mode = TickMode::Off;
                (settled, None)
            }
        }
    });
    emit_settled(settled);
    next
}

pub fn mark(key: &str, kind: &'static str, at: i64) {
    if on().is_none() {
        return;
    }
    with(|book| {
        book.marks
            .entry(key.to_owned())
            .or_default()
            .push((kind, at));
    });
    arm_if_needed();
}

pub fn view_shown(key: &str, at: i64) {
    let wanted = with(|book| {
        book.pending.iter().any(|(p, _)| match p {
            Pending::Switch { key: k, t0, .. } => {
                k == key && first(book, key, VIEW, *t0, i64::MAX).is_none()
            }
            _ => false,
        })
    });
    if wanted {
        mark(key, VIEW, at);
    }
}

pub fn frame_presented(at: i64) {
    let keys = with(|book| std::mem::take(&mut book.awaiting_frame));
    for key in keys {
        mark(&key, FRAME, at);
    }
}

fn first(book: &Book, key: &str, kind: &str, from: i64, until: i64) -> Option<i64> {
    book.marks
        .get(key)?
        .iter()
        .filter(|(k, at)| *k == kind && *at >= from - 1 && *at < until)
        .map(|(_, at)| *at)
        .min()
}

fn begin(pending: Pending) {
    let Some(consent) = on() else {
        return;
    };
    with(|book| book.pending.push((pending, Some(consent))));
    arm_if_needed();
}

pub fn begin_switch(key: &str, t0: i64, heard: i64) {
    if on().is_none() {
        return;
    }
    with(|book| book.awaiting_frame.push(key.to_owned()));
    begin(Pending::Switch {
        key: key.to_owned(),
        t0,
        heard,
    });
}

pub fn begin_new_tab(key: &str, t0: i64, heard: i64) {
    begin(Pending::NewTab {
        key: key.to_owned(),
        t0,
        heard,
        bar_settled: false,
    });
}

pub fn begin_navigate(key: &str, t0: i64) {
    if on().is_none() {
        return;
    }
    with(|book| {
        for (pending, _) in book.pending.iter_mut() {
            if let Pending::Navigate {
                key: k,
                until: until @ None,
                ..
            } = pending
                && k == key
            {
                *until = Some(t0);
            }
        }
    });
    begin(Pending::Navigate {
        key: key.to_owned(),
        t0,
        until: None,
    });
}

pub fn in_flight(end: i64) -> Option<&'static str> {
    with(|book| {
        book.pending
            .iter()
            .rev()
            .map(|(pending, _)| match pending {
                Pending::NewTab { t0, .. } => (*t0, "newTab"),
                Pending::Switch { t0, .. } => (*t0, "switchTab"),
                Pending::Navigate { t0, .. } => (*t0, "navigate"),
            })
            .find(|(t0, _)| *t0 <= end)
            .map(|(_, action)| action)
    })
}

pub fn bar_committed(key: &str, at: i64) {
    if on().is_none() {
        return;
    }
    with(|book| book.awaiting_frame.push(key.to_owned()));
    mark(key, BAR, at);
}

pub fn bar_focused(key: &str, at: i64) {
    mark(key, TYPEABLE, at);
}

pub fn keystroke(key: &str, at: i64) {
    mark(key, KEY, at);
}

pub fn suggestions(key: &str, at: i64) {
    mark(key, SUGGEST, at);
}

fn since(at: Option<i64>, from: Option<i64>) -> Option<f64> {
    Some((at? - from?) as f64)
}

struct Taken {
    samples: Vec<(&'static str, f64)>,
    counts: Vec<&'static str>,
}

fn settle_one(book: &mut Book, pending: &mut Pending, now: i64, taken: &mut Taken) -> bool {
    match pending {
        Pending::NewTab {
            key,
            t0,
            heard,
            bar_settled,
        } => {
            let Some(bar_at) = first(book, key, BAR, *t0, i64::MAX) else {
                if now - *t0 < NEW_TAB_BAR_WAIT_MS {
                    return false;
                }
                taken.counts.push("j2_no_bar");
                return true;
            };
            if !*bar_settled {
                let typeable = first(book, key, TYPEABLE, *t0, i64::MAX);
                if typeable.is_none() && now - *t0 < NEW_TAB_BAR_WAIT_MS {
                    return false;
                }
                *bar_settled = true;
                taken.samples.push(("j2_js", (*heard - *t0) as f64));
                taken.samples.push(("j2_commit", (bar_at - *t0) as f64));
                if let Some(ms) = since(first(book, key, FRAME, bar_at, i64::MAX), Some(*t0)) {
                    taken.samples.push(("j2_shown", ms));
                }
                if let Some(ms) = since(typeable, Some(*t0)) {
                    taken.samples.push(("j2_typeable", ms));
                }
            }
            let key_at = first(book, key, KEY, bar_at, i64::MAX);
            if let Some(key_at) = key_at {
                let shown = first(book, key, SUGGEST, key_at, i64::MAX);
                if shown.is_none() && now - key_at < NEW_TAB_BAR_WAIT_MS {
                    return false;
                }
                if let Some(ms) = since(shown, Some(key_at)) {
                    taken.samples.push(("j2_suggest", ms));
                }
                return true;
            }
            now - *t0 > NEW_TAB_GIVE_UP_MS
        }
        Pending::Switch { key, t0, heard } => {
            let end = *t0 + SWITCH_WINDOW_MS;
            if now < *t0 + SWITCH_SETTLE_MS {
                return false;
            }
            let shown = first(book, key, SHOWN, *t0, end);
            let started = first(book, key, REQUEST, *t0, end)
                .or_else(|| first(book, key, START, *t0, end))
                .filter(|at| shown.is_none_or(|shown| *at < shown));
            let fcp = started.and_then(|_| first(book, key, FCP, *t0, i64::MAX));
            if started.is_some() && fcp.is_none() && now - *t0 < SWITCH_LOAD_GIVE_UP_MS {
                return false;
            }
            let frame = first(book, key, FRAME, *t0, i64::MAX);
            let view = first(book, key, VIEW, *t0, end);
            let (kind, total) = if started.is_some() {
                ("j3_load", fcp)
            } else if shown.is_some() {
                ("j3_cold", shown)
            } else if view.is_some() {
                ("j3_warm", view)
            } else {
                ("j3_other", frame)
            };
            taken.samples.push(("j3_js", (*heard - *t0) as f64));
            for (name, at) in [
                ("j3_frame", frame),
                ("j3_view", view),
                ("j3_page", shown),
                ("j3_total", total),
                (
                    if started.is_some() {
                        "j3_load_fcp"
                    } else {
                        "j3_ready"
                    },
                    total,
                ),
            ] {
                if let Some(ms) = since(at, Some(*t0)) {
                    taken.samples.push((name, ms));
                }
            }
            if started.is_some() && fcp.is_none() {
                taken.counts.push("j3_load_no_paint");
            }
            taken.counts.push(kind);
            true
        }
        Pending::Navigate { key, t0, until } => {
            let limit = until.unwrap_or(i64::MAX);
            let request = first(book, key, REQUEST, *t0, limit);
            let Some(request) = request else {
                if now - *t0 < NAVIGATE_REQUEST_WAIT_MS && until.is_none() {
                    return false;
                }
                taken.counts.push("j4_no_load");
                return true;
            };
            let fcp = first(book, key, FCP, *t0, limit);
            if fcp.is_none() && now - *t0 < NAVIGATE_PAINT_WAIT_MS && until.is_none() {
                return false;
            }
            taken.samples.push(("j4_request", (request - *t0) as f64));
            for (name, at, from) in [
                ("j4_start", first(book, key, START, *t0, limit), *t0),
                ("j4_commit", first(book, key, COMMIT, *t0, limit), *t0),
                ("j4_fcp", fcp, *t0),
                ("j4_engine", fcp, request),
            ] {
                if let Some(ms) = since(at, Some(from)) {
                    taken.samples.push((name, ms));
                }
            }
            if fcp.is_none() {
                taken.counts.push(if until.is_none() {
                    "j4_no_paint"
                } else {
                    "j4_replaced"
                });
            }
            true
        }
    }
}

fn settle_locked(book: &mut Book, now: i64) -> Vec<(Taken, Option<Consent>)> {
    for list in book.marks.values_mut() {
        list.retain(|(_, at)| now - at < MARK_KEEP_MS);
    }
    book.marks.retain(|_, list| !list.is_empty());
    let mut pending = std::mem::take(&mut book.pending);
    let mut out = Vec::new();
    pending.retain_mut(|(p, consent)| {
        let mut taken = Taken {
            samples: Vec::new(),
            counts: Vec::new(),
        };
        let done = settle_one(book, p, now, &mut taken);
        if done {
            out.push((taken, consent.clone()));
        }
        !done
    });
    book.pending.extend(pending);
    out
}

fn emit_settled(settled: Vec<(Taken, Option<Consent>)>) {
    for (taken, consent) in settled {
        for (name, ms) in taken.samples {
            perf::sample_for(consent.as_ref(), name, ms);
        }
        for what in taken.counts {
            perf::count_for(consent.as_ref(), what);
        }
    }
}

pub fn settle(now: i64) {
    let settled = with(|book| settle_locked(book, now));
    emit_settled(settled);
}

pub fn clear() {
    crate::scope::here(|scope| *scope.journeys.lock() = None);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sharing() -> crate::scope::Entered {
        let scope = crate::scope::isolated();
        assert!(crate::consent::publish_period(true, Some("journeys-test")));
        clear();
        scope
    }

    fn taken() -> serde_json::Map<String, serde_json::Value> {
        perf::take(crate::consent::consent_now().as_ref())
    }

    #[test]
    fn the_latest_journey_begun_before_a_moment_is_the_one_in_flight() {
        let _scope = sharing();
        assert_eq!(in_flight(5_000), None);
        begin_switch("s", 1_000, 1_000);
        begin_navigate("n", 2_000);
        begin_new_tab("t", 3_000, 3_001);
        assert_eq!(in_flight(1_500), Some("switchTab"));
        assert_eq!(in_flight(2_500), Some("navigate"));
        assert_eq!(in_flight(3_000), Some("newTab"));
        assert_eq!(in_flight(900), None);
        settle(3_000 + SWITCH_SETTLE_MS);
        assert_eq!(in_flight(9_000), Some("newTab"));
    }

    #[test]
    fn a_navigation_samples_request_commit_and_first_paint_from_its_start() {
        let _scope = sharing();
        begin_navigate("t", 1_000);
        mark("t", REQUEST, 1_020);
        mark("t", COMMIT, 1_200);
        mark("t", FCP, 1_450);
        settle(1_500);
        let props = taken();
        assert_eq!(props["j4_request_p50"], 20);
        assert_eq!(props["j4_commit_p50"], 200);
        assert_eq!(props["j4_fcp_p50"], 450);
        assert_eq!(props["j4_engine_p50"], 430);
        assert!(!props.contains_key("j4_no_paint"));
    }

    #[test]
    fn a_navigation_replaced_before_it_painted_counts_as_replaced() {
        let _scope = sharing();
        begin_navigate("t", 1_000);
        mark("t", REQUEST, 1_010);
        begin_navigate("t", 1_300);
        mark("t", REQUEST, 1_310);
        mark("t", FCP, 1_600);
        settle(1_700);
        let props = taken();
        assert_eq!(props["j4_replaced"], 1);
        assert_eq!(props["j4_fcp_n"], 1);
    }

    #[test]
    fn a_tab_switch_reports_its_kind_and_total() {
        let _scope = sharing();
        begin_switch("warm", 1_000, 1_002);
        frame_presented(1_016);
        mark("warm", VIEW, 1_030);
        begin_switch("cold", 2_000, 2_001);
        frame_presented(2_016);
        mark("cold", SHOWN, 2_090);
        settle(1_000 + SWITCH_SETTLE_MS);
        settle(2_000 + SWITCH_SETTLE_MS);
        let props = taken();
        assert_eq!(props["j3_warm"], 1);
        assert_eq!(props["j3_cold"], 1);
        assert_eq!(props["j3_frame_p50"], 16);
        assert_eq!(props["j3_total_n"], 2);
    }

    #[test]
    fn a_link_followed_just_after_a_switch_is_not_timed_as_the_switch() {
        let _scope = sharing();
        begin_switch("t", 1_000, 1_001);
        mark("t", SHOWN, 1_049);
        mark("t", REQUEST, 1_900);
        mark("t", FCP, 2_806);
        settle(1_000 + SWITCH_SETTLE_MS);
        let props = taken();
        assert_eq!(props["j3_cold"], 1);
        assert!(!props.contains_key("j3_load"));
        assert_eq!(props["j3_total_max"], 49);
        assert_eq!(props["j3_ready_max"], 49);
    }

    #[test]
    fn a_page_that_had_to_load_is_kept_out_of_the_ready_time() {
        let _scope = sharing();
        begin_switch("ready", 1_000, 1_001);
        view_shown("ready", 1_011);
        begin_switch("asleep", 1_000, 1_001);
        view_shown("asleep", 1_012);
        mark("asleep", REQUEST, 1_020);
        mark("asleep", FCP, 4_273);
        begin_switch("unpainted", 1_000, 1_001);
        mark("unpainted", REQUEST, 1_020);
        settle(1_000 + SWITCH_LOAD_GIVE_UP_MS);
        let props = taken();
        assert_eq!(
            (&props["j3_warm"], &props["j3_load"]),
            (&1.into(), &2.into())
        );
        assert_eq!(props["j3_ready_n"], 1);
        assert_eq!(props["j3_ready_p95"], 11);
        assert_eq!(props["j3_load_fcp_n"], 1);
        assert_eq!(props["j3_load_fcp_p95"], 3_273);
        assert_eq!(props["j3_load_no_paint"], 1);
        assert_eq!(props["j3_total_n"], 2);
    }

    #[test]
    fn a_switch_is_a_load_exactly_when_its_request_came_before_its_page_was_shown() {
        let times = [None, Some(1_010), Some(1_020), Some(1_030)];
        for request in times {
            for shown in times {
                for fcp in times {
                    let _scope = sharing();
                    begin_switch("t", 1_000, 1_001);
                    for (kind, at) in [(REQUEST, request), (SHOWN, shown), (FCP, fcp)] {
                        if let Some(at) = at {
                            mark("t", kind, at);
                        }
                    }
                    settle(1_000 + SWITCH_LOAD_GIVE_UP_MS);
                    let props = taken();
                    let loads = request.is_some_and(|at| shown.is_none_or(|shown| at < shown));
                    let case = format!("request {request:?}, shown {shown:?}, fcp {fcp:?}");
                    let has = |name: &str| props.contains_key(name);
                    assert_eq!(has("j3_load"), loads, "{case}");
                    assert_eq!(has("j3_load_fcp_n"), loads && fcp.is_some(), "{case}");
                    assert_eq!(has("j3_load_no_paint"), loads && fcp.is_none(), "{case}");
                    assert_eq!(has("j3_ready_n"), !loads && shown.is_some(), "{case}");
                    assert_eq!(
                        has("j3_total_n"),
                        has("j3_load_fcp_n") || has("j3_ready_n"),
                        "{case}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_view_is_marked_once_and_only_for_a_pending_switch() {
        let _scope = sharing();
        view_shown("idle", 900);
        begin_switch("v", 1_000, 1_001);
        view_shown("v", 1_020);
        view_shown("v", 1_040);
        settle(1_000 + SWITCH_SETTLE_MS);
        let props = taken();
        assert_eq!(props["j3_view_p50"], 20);
        assert_eq!(props["j3_view_n"], 1);
        assert_eq!(props["j3_warm"], 1);
    }

    #[test]
    fn a_new_tab_samples_its_bar_and_when_it_became_typeable() {
        let _scope = sharing();
        bar_committed("n", 1_040);
        begin_new_tab("n", 1_000, 1_004);
        frame_presented(1_060);
        bar_focused("n", 1_070);
        keystroke("n", 1_500);
        suggestions("n", 1_540);
        settle(1_600);
        let props = taken();
        assert_eq!(props["j2_commit_p50"], 40);
        assert_eq!(props["j2_shown_p50"], 60);
        assert_eq!(props["j2_typeable_p50"], 70);
        assert_eq!(props["j2_suggest_p50"], 40);
    }

    #[test]
    fn nothing_is_kept_while_sharing_is_off() {
        let _scope = crate::scope::isolated();
        clear();
        begin_navigate("t", 1_000);
        mark("t", REQUEST, 1_020);
        settle(40_000);
        assert!(taken().is_empty());
    }

    #[test]
    fn journey_timer_stops_once_pending_and_marks_drain() {
        let _scope = sharing();
        let generation = with(|book| {
            book.tick_mode = TickMode::Pending;
            book.tick_gen = 1;
            book.tick_gen
        });
        begin_navigate("nav", 1_000);
        mark("nav", REQUEST, 1_020);
        assert_eq!(tick(generation, 2_000), Some(crate::JOURNEY_TICK));
        assert_eq!(tick(generation + 1, 2_000), None);
        mark("nav", FCP, 2_100);
        let mark_wait = tick(generation, 2_200).expect("marks still waiting to expire");
        assert!(mark_wait >= Duration::from_secs(100));
        assert_eq!(with(|book| book.tick_mode), TickMode::MarksOnly);
        assert_eq!(tick(generation, 2_100 + MARK_KEEP_MS + 1), None);
        assert_eq!(with(|book| book.tick_mode), TickMode::Off);
    }
}
