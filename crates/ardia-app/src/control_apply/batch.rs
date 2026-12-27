use serde_json::{Value, json};

use super::{OpResult, Runner};
use crate::control_ops::Op;
use crate::coordinator::AppCoordinator;

struct Applied {
    ops: Vec<Op>,
    results: Vec<OpResult>,
    error: Option<Value>,
}

impl Applied {
    fn answer(&self, c: &AppCoordinator) -> Value {
        let mut runner = Runner::new(c);
        runner.results = self.results.clone();
        let (tabs, groups, windows) = runner.settled(&self.ops);
        let results: Vec<Value> = runner
            .results
            .iter()
            .zip(&self.ops)
            .map(|(result, op)| result.to_value(op.name))
            .collect();
        let mut out = json!({
            "ok": self.error.is_none(),
            "applied": runner.results.len(),
            "results": results,
        });
        if let Some(error) = &self.error {
            out["error"] = error.clone();
        }
        out["tabs"] = tabs;
        out["groups"] = groups;
        out["windows"] = windows;
        out
    }
}

impl AppCoordinator {
    pub(crate) fn control_apply(&self, params: &Value) -> Result<Value, crate::ipc::ControlError> {
        Ok(self.apply_ops(params)?.answer(self))
    }

    pub(crate) fn control_apply_then(
        &self,
        connection: u64,
        params: &Value,
        done: impl FnOnce(Result<Value, crate::ipc::ControlError>) + Send + 'static,
    ) {
        let _span = ardia_profile::span(ardia_profile::Span::ControlHandler);
        let applied = match self
            .control_takes(connection, "apply", params)
            .and_then(|()| self.apply_ops(params))
        {
            Ok(applied) => applied,
            Err(problem) => return done(Err(problem)),
        };
        let at_once = applied.answer(self);
        let Some(copy) = applied.results.last().and_then(|last| last.left.clone()) else {
            return done(Ok(at_once));
        };
        let weak = self.weak();
        self.spawn(async move {
            crate::control_ops::focus::settle_pin_move(&weak, &copy).await;
            done(Ok(match weak.upgrade() {
                Some(c) if c.control_admits(connection, "apply").is_ok() => applied.answer(&c),
                _ => at_once,
            }));
        });
    }

    fn apply_ops(&self, params: &Value) -> Result<Applied, crate::ipc::ControlError> {
        if let Some(fields) = params.as_object() {
            let unknown: Vec<&str> = fields
                .keys()
                .map(String::as_str)
                .filter(|key| *key != "ops")
                .collect();
            if !unknown.is_empty() {
                return Err(crate::ipc::ControlError::new(
                    "bad_request",
                    format!("apply takes ops, not {}.", unknown.join(", ")),
                ));
            }
        }
        let mut ops = match crate::control_ops::parse_ops(params.get("ops")) {
            Ok(ops) => ops,
            Err(problem) => {
                ardia_telemetry::counts::count("cli_edit_failures");
                return Err(crate::ipc::ControlError::new(problem.code, problem.message));
            }
        };
        let mut runner = Runner::new(self);
        let mut error: Option<Value> = None;
        let last = ops.len().saturating_sub(1);
        for (index, op) in ops.iter_mut().enumerate() {
            runner.more_to_come = index < last;
            if !self.program_control_on() {
                error = Some(
                    json!({ "index": index, "code": "failed", "message": crate::ipc::CONTROL_OFF }),
                );
                break;
            }
            match runner.run_op(op) {
                Ok(result) => runner.ran(result),
                Err(problem) => {
                    let mut detail = json!({
                        "index": index,
                        "code": problem.code,
                        "message": format!("Operation {index} ({}): {}", op.name, problem.message),
                    });
                    if let Some(changed) = problem.changed.filter(|c| !c.is_empty()) {
                        detail["changed"] = changed.to_value();
                    }
                    error = Some(detail);
                    break;
                }
            }
        }
        let applied = &ops[..runner.results.len()];
        let group_edits = applied
            .iter()
            .filter(|op| op.name.starts_with("group."))
            .count();
        ardia_telemetry::counts::add("cli_tab_edits", (applied.len() - group_edits) as u64);
        ardia_telemetry::counts::add("cli_group_edits", group_edits as u64);
        if error.is_some() {
            ardia_telemetry::counts::count("cli_edit_failures");
        }
        let results = runner.results;
        Ok(Applied {
            ops,
            results,
            error,
        })
    }
}
