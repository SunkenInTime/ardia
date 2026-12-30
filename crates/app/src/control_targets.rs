use std::collections::HashMap;
use std::time::Duration;

use engine::TabInfo;
use serde_json::{Value, json};
use state::TabId;

use crate::control_methods::{automation_windows, params_problem};
use crate::control_scope::{ControlScope, PerScope};
use crate::coordinator::AppCoordinator;
use crate::ipc::ControlError;

const TARGET_LOOKUP: Duration = Duration::from_secs(1);
const TARGET_INFO: &str = "Target.getTargetInfo";

#[derive(Default)]
struct Known {
    target: String,
    current: Option<String>,
    generation: u64,
    ticket: u64,
}

#[derive(Default)]
struct Generations {
    last: HashMap<String, Known>,
    tickets: u64,
}

static GENERATIONS: PerScope<Generations> = PerScope::new();

pub const STALE_LOOKUP: u64 = 0;

pub fn awaits_first_document(info: &TabInfo) -> bool {
    info.loading && info.committed_initial && !info.initial_document_accessed
}

fn shows_its_page(engine: &dyn engine::BrowserEngine, tab: engine::EngineTabId) -> bool {
    engine
        .tab_info(tab)
        .is_ok_and(|info| !info.closed && !info.discarded && !awaits_first_document(&info))
}

pub fn target_of(answer: &Value) -> Option<String> {
    answer
        .get("targetInfo")
        .and_then(|info| info.get("targetId"))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

pub fn lookup_ticket() -> u64 {
    GENERATIONS.with(|book| {
        book.tickets += 1;
        book.tickets
    })
}

pub fn record_target(tab: &str, ticket: u64, target: Option<String>) -> (Option<String>, u64) {
    GENERATIONS.with(|book| {
        let known = book.last.entry(tab.to_owned()).or_default();
        if ticket == STALE_LOOKUP || ticket < known.ticket {
            return (known.current.clone(), known.generation);
        }
        known.ticket = ticket;
        if let Some(id) = &target
            && known.target != *id
        {
            known.target = id.clone();
            known.generation += 1;
        }
        known.current = target;
        (known.current.clone(), known.generation)
    })
}

pub fn record_retired_target(tab: &str, ticket: u64) -> (Option<String>, u64) {
    GENERATIONS.with(|book| {
        let known = book.last.entry(tab.to_owned()).or_default();
        if ticket < known.ticket {
            return (known.current.clone(), known.generation);
        }
        telemetry::counts::count("cli_windows_retired_targets");
        known.ticket = ticket;
        known.current = None;
        (None, known.generation)
    })
}

pub fn record_targets(
    found: Vec<(String, u64, Option<String>)>,
) -> HashMap<String, (Option<String>, u64)> {
    found
        .into_iter()
        .map(|(tab, ticket, target)| {
            let recorded = record_target(&tab, ticket, target);
            (tab, recorded)
        })
        .collect()
}

pub fn forget_targets_except(keep: impl Fn(&str) -> bool) {
    GENERATIONS.with(|book| book.last.retain(|tab, _| keep(tab)));
}

pub fn with_targets(mut windows: Value, targets: &HashMap<String, (Option<String>, u64)>) -> Value {
    for window in windows.as_array_mut().into_iter().flatten() {
        for tab in window
            .get_mut("tabs")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            let id = tab.get("id").and_then(Value::as_str).unwrap_or_default();
            let (target, generation) = targets.get(id).cloned().unwrap_or((None, 0));
            if let Some(fields) = tab.as_object_mut() {
                fields.insert("targetId".into(), json!(target));
                fields.insert("pageGeneration".into(), json!(generation));
            }
        }
    }
    windows
}

fn tab_ids(windows: &Value) -> Vec<String> {
    windows
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|w| {
            w.get("tabs")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .filter_map(|t| t.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect()
}

impl AppCoordinator {
    pub fn read_windows(
        &self,
        params: &Value,
        done: impl FnOnce(Result<Value, ControlError>) + Send + 'static,
    ) {
        if let Some(problem) = params_problem("windows", params, &[]) {
            return done(Err(problem));
        }
        let state = self.store().snapshot();
        let windows = automation_windows(&state);
        forget_targets_except(|tab| state.tabs.contains_key(&TabId::new(tab)));
        let ids = tab_ids(&windows);
        let Some(engine) = self.engine() else {
            return done(Ok(windows));
        };
        let mut lookups = Vec::new();
        let mut settled: Vec<(String, u64, Option<String>)> = Vec::new();
        for id in ids {
            let ticket = lookup_ticket();
            let live = self
                .engine_tab(&TabId::new(&id))
                .filter(|tab| shows_its_page(&*engine, *tab));
            match live {
                Some(tab) => lookups.push((
                    id,
                    ticket,
                    tab,
                    engine.devtools_call(tab, TARGET_INFO, None, TARGET_LOOKUP),
                )),
                None => settled.push((id, ticket, None)),
            }
        }
        let mut targets = record_targets(settled);
        if lookups.is_empty() {
            return done(Ok(with_targets(windows, &targets)));
        }
        let me = self.weak();
        let scope = ControlScope::current();
        self.spawn(async move {
            let recorded =
                futures::future::join_all(lookups.into_iter().map(|(id, ticket, tab, reply)| {
                    let me = me.clone();
                    async move {
                        let answer = reply.await;
                        let bound = me.upgrade().is_some_and(|me| {
                            me.engine_tab(&TabId::new(&id)) == Some(tab)
                                && me
                                    .engine()
                                    .is_some_and(|engine| shows_its_page(&*engine, tab))
                        });
                        let _scope = scope.enter();
                        let recorded = if bound {
                            let target = answer.ok().as_ref().and_then(target_of);
                            record_target(&id, ticket, target)
                        } else {
                            record_retired_target(&id, ticket)
                        };
                        (id, recorded)
                    }
                }))
                .await;
            targets.extend(recorded);
            done(Ok(with_targets(windows, &targets)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_lookups_and_cleanup_are_isolated_by_control_scope() {
        for order in (0u8..64).filter(|order| order.count_ones() == 3) {
            let scopes = [ControlScope::fresh(), ControlScope::fresh()];
            let mut steps = [0; 2];
            let mut tickets = [STALE_LOOKUP; 2];
            let tab = "shared-tab";
            for turn in 0..6 {
                let side = usize::from((order >> turn) & 1);
                let _scope = scopes[side].enter();
                match steps[side] {
                    0 => tickets[side] = lookup_ticket(),
                    1 => {
                        let target = Some(format!("target-{side}"));
                        assert_eq!(
                            record_target(tab, tickets[side], target.clone()),
                            (target, 1),
                            "order {order:06b}, step {turn}"
                        );
                    }
                    2 if side == 0 => forget_targets_except(|_| false),
                    2 => assert_eq!(record_retired_target(tab, lookup_ticket()), (None, 1)),
                    _ => unreachable!(),
                }
                steps[side] += 1;
            }
        }
    }

    #[test]
    fn a_lookup_for_a_retired_engine_tab_never_returns_its_old_target() {
        let _scope = ControlScope::isolated();
        let tab = "tab-targets-retired".to_owned();
        let first = record_targets(vec![(tab.clone(), lookup_ticket(), Some("OLD".into()))]);
        assert_eq!(first[&tab], (Some("OLD".into()), 1));
        let retired = lookup_ticket();
        assert_eq!(record_retired_target(&tab, retired), (None, 1));
        let newer = lookup_ticket();
        let fresh = record_target(&tab, newer, Some("NEW".into()));
        assert_eq!(fresh, (Some("NEW".into()), 2));
        assert_eq!(
            record_retired_target(&tab, retired),
            (Some("NEW".into()), 2),
            "an older retired lookup never hides a newer answer"
        );
    }

    #[test]
    fn a_new_target_id_starts_a_new_page_generation() {
        let _scope = ControlScope::isolated();
        let tab = "tab-targets-generation".to_owned();
        let first = record_targets(vec![(tab.clone(), lookup_ticket(), Some("T1".into()))]);
        assert_eq!(first[&tab], (Some("T1".into()), 1));
        let same = record_targets(vec![(tab.clone(), lookup_ticket(), Some("T1".into()))]);
        assert_eq!(same[&tab].1, 1);
        let asleep = record_targets(vec![(tab.clone(), lookup_ticket(), None)]);
        assert_eq!(asleep[&tab], (None, 1));
        let swapped = record_targets(vec![(tab.clone(), lookup_ticket(), Some("T2".into()))]);
        assert_eq!(swapped[&tab], (Some("T2".into()), 2));
        let unknown = record_targets(vec![("tab-never-seen".into(), lookup_ticket(), None)]);
        assert_eq!(unknown["tab-never-seen"], (None, 0));
    }

    #[test]
    fn an_older_lookup_finishing_late_never_overwrites_a_newer_target() {
        let _scope = ControlScope::isolated();
        let tab = "tab-targets-late-batch";
        let older = lookup_ticket();
        let newer = lookup_ticket();
        assert_eq!(
            record_target(tab, newer, Some("T2".into())),
            (Some("T2".into()), 1)
        );
        assert_eq!(
            record_target(tab, older, Some("T1".into())),
            (Some("T2".into()), 1)
        );
        assert_eq!(
            record_target(tab, STALE_LOOKUP, Some("T3".into())),
            (Some("T2".into()), 1)
        );
        assert_eq!(
            record_target(tab, lookup_ticket(), Some("T2".into())),
            (Some("T2".into()), 1)
        );
        assert_eq!(
            record_target(tab, lookup_ticket(), Some("T3".into())),
            (Some("T3".into()), 2)
        );
    }

    #[test]
    fn target_fields_follow_the_group_field() {
        let windows = json!([{ "id": "w", "tabs": [{ "id": "a", "group": null }, { "id": "b", "group": null }] }]);
        let targets = HashMap::from([("a".to_owned(), (Some("T".to_owned()), 3))]);
        let shown = with_targets(windows, &targets);
        let a = shown[0]["tabs"][0].as_object().unwrap();
        let keys: Vec<&str> = a.keys().map(String::as_str).collect();
        assert_eq!(keys, ["id", "group", "targetId", "pageGeneration"]);
        assert_eq!(shown[0]["tabs"][0]["targetId"], "T");
        assert_eq!(shown[0]["tabs"][0]["pageGeneration"], 3);
        assert_eq!(shown[0]["tabs"][1]["targetId"], Value::Null);
        assert_eq!(shown[0]["tabs"][1]["pageGeneration"], 0);
    }

    #[test]
    fn hostile_target_answers_give_no_target() {
        for answer in [
            json!(null),
            json!("x"),
            json!({ "targetInfo": [] }),
            json!({ "targetInfo": { "targetId": 7 } }),
            json!({ "targetInfo": { "targetId": "" } }),
            json!({ "targetInfo": { "targetId": { "a": 1 } } }),
        ] {
            assert_eq!(target_of(&answer), None, "{answer}");
        }
        assert_eq!(
            target_of(&json!({ "targetInfo": { "targetId": "ABC" } })),
            Some("ABC".into())
        );
    }

    #[test]
    fn the_shared_hostile_inputs_only_ever_echo_a_target_string() {
        for value in crate::control_ops::tests::shared_hostile_values() {
            let answer = json!({ "targetInfo": { "targetId": value } });
            match (&value, target_of(&answer)) {
                (Value::String(text), Some(found)) => assert_eq!(&found, text),
                (Value::String(text), None) => assert!(text.is_empty()),
                (_, found) => assert_eq!(found, None, "{value}"),
            }
            let id = value.as_str().unwrap_or_default().to_owned();
            let row = json!({ "id": value });
            let windows = json!([{ "id": value, "tabs": [row, value] }]);
            let shown = with_targets(windows, &HashMap::from([(id, (target_of(&answer), 1))]));
            assert!(serde_json::to_string(&shown).is_ok());
        }
    }

    #[test]
    fn a_tab_still_waiting_for_its_first_document_has_no_target() {
        let info = TabInfo {
            loading: true,
            committed_initial: true,
            ..TabInfo::default()
        };
        assert!(awaits_first_document(&info));
        assert!(!awaits_first_document(&TabInfo {
            initial_document_accessed: true,
            ..info
        }));
        assert!(!awaits_first_document(&TabInfo::default()));
    }
}
